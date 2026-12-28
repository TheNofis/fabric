//! The hotspot's settings, in the file the Python shell keeps too, and as a NetworkManager profile.
//!
//! No root is needed: the profile belongs to this user alone (`connection.permissions`), so NetworkManager lets
//! them change it. It runs the access point, DHCP and the address translation itself (`ipv4.method shared`).

use super::nm::{Profile, Settings as Wire};
use crate::store::JsonFile;
use serde::Serialize;
use std::{fs, io::{self, Read, Write}, os::unix::fs::{OpenOptionsExt, PermissionsExt}, path::PathBuf};
use zbus::zvariant::Value;

pub const PROFILE: &str = "fabric-hotspot";
/// As shown and as NetworkManager calls them; the file says "auto" for "".
pub const BANDS: [(&str, &str); 3] = [("Auto", ""), ("2.4 GHz", "bg"), ("5 GHz", "a")];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Settings {
    pub ssid: String,
    pub password: String,
    /// "auto", "bg", "a".
    pub band: String,
    /// Of our profile.
    pub uuid: String,
}

/// What is wrong with a name or a password, in words for the user.
pub fn mistake(ssid: &str, password: &str) -> Option<&'static str> {
    match (ssid.trim().len(), password.chars().count(), password.len()) {
        (0, ..) => Some("Enter a network name"),
        (33.., ..) => Some("Network name must be 32 bytes or less"),
        (_, ..8, _) => Some("Password must be at least 8 characters"),
        (_, _, 64..) => Some("Password must be 63 characters or less"),
        _ => None,
    }
}

impl Settings {
    /// Fills what is missing or cannot be used.
    fn clean(ssid: &str, password: &str, band: &str, uuid: &str) -> Self {
        let ssid = ssid.trim();
        let ssid = ssid[..ssid.floor_char_boundary(32)].to_owned();
        Self {
            ssid: if ssid.is_empty() { default_ssid() } else { ssid },
            password: if mistake("-", password).is_none() { password.to_owned() } else { random_password().unwrap_or_default() },
            band: if ["bg", "a"].contains(&band) { band } else { "auto" }.to_owned(),
            uuid: uuid.trim().to_owned(),
        }
    }

    pub fn of(profile: &Profile, password: &str) -> Self {
        Self::clean(&profile.ssid, password, &profile.band, if profile.own { &profile.uuid } else { "" })
    }

    pub fn band_label(&self) -> &'static str {
        BANDS.iter().find(|band| band.1 == self.band).map_or("Auto", |band| band.0)
    }

    /// Puts the settings into a profile, new or read from NetworkManager; what else is in it stays.
    pub fn write(&self, profile: &mut Wire<'_>, interface: &str) {
        let mut set = |setting: &str, key: &str, value: Value<'static>| { profile.entry(setting.into()).or_default().insert(key.into(), value); };
        set("connection", "interface-name", interface.to_owned().into());
        set("802-11-wireless", "ssid", self.ssid.clone().into_bytes().into());
        set("802-11-wireless", "mode", "ap".into());
        set("802-11-wireless-security", "key-mgmt", "wpa-psk".into());
        set("802-11-wireless-security", "psk", self.password.clone().into());
        set("ipv4", "method", "shared".into());
        set("ipv6", "method", "ignore".into());
        if self.band != "auto" {
            set("802-11-wireless", "band", self.band.clone().into());
        } else if let Some(wireless) = profile.get_mut("802-11-wireless") {
            wireless.remove("band");
        }
        if let Some(wireless) = profile.get_mut("802-11-wireless") {
            wireless.remove("channel"); // of another band
        }
    }

    /// A new profile, seen and changed by `user` only.
    pub fn profile(&self, interface: &str, user: &str) -> Wire<'static> {
        let connection = [
            ("id", PROFILE.into()), ("uuid", self.uuid.clone().into()), ("type", "802-11-wireless".into()), ("autoconnect", false.into()),
            ("permissions", vec![format!("user:{user}:")].into()),
        ];
        let mut profile = Wire::from([("connection".into(), connection.map(|(key, value)| (key.into(), value)).into())]);
        self.write(&mut profile, interface);
        profile
    }
}

fn default_ssid() -> String {
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let host: String = host.split('.').next().unwrap_or_default().trim().chars().take(24).collect();
    if host.is_empty() { "Fabric-Hotspot".into() } else { format!("{host}-AP") }
}

fn random_password() -> io::Result<String> {
    const LETTERS: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut bytes = [0; 64];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    // above 247 the first letters would come up more often
    Ok(bytes.into_iter().filter(|&byte| byte < 248).take(10).map(|byte| char::from(LETTERS[usize::from(byte % 62)])).collect())
}

pub struct Store {
    path: PathBuf,
    pub settings: Settings,
    /// They come from the file, not from us.
    pub stored: bool,
}

impl Store {
    pub fn open(path: PathBuf) -> Self {
        let stored = path.exists();
        let file: serde_json::Map<String, serde_json::Value> = JsonFile::new(&path).load();
        let text = |key: &str| file.get(key).and_then(|value| value.as_str()).unwrap_or_default();
        let settings = Settings::clean(text("ssid"), text("password"), text("band"), text("uuid"));
        Self { stored: stored && !file.is_empty(), path, settings }
    }

    /// Only the user may read the file, from its first byte on.
    pub fn save(&mut self, settings: Settings) -> Result<(), String> {
        if self.stored && self.settings == settings {
            return Ok(());
        }
        let write = || {
            if let Some(directory) = self.path.parent() {
                fs::create_dir_all(directory)?;
            }
            let temporary = self.path.with_extension("tmp");
            let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
            file.set_permissions(fs::Permissions::from_mode(0o600))?; // one left behind may be wider
            file.write_all(&serde_json::to_vec(&settings)?)?;
            fs::rename(temporary, &self.path)
        };
        write().map_err(|error: io::Error| format!("Couldn't save the settings: {error}"))?;
        (self.settings, self.stored) = (settings, true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistakes() {
        assert_eq!(mistake("MyAP", "secret12"), None);
        assert_eq!(mistake("  ", "secret12"), Some("Enter a network name"));
        assert!(mistake(&"a".repeat(33), "secret12").is_some() && mistake(&"я".repeat(17), "secret12").is_some());
        assert!(mistake("MyAP", "short").is_some() && mistake("MyAP", &"a".repeat(64)).is_some());
        assert!(mistake("MyAP", &"a".repeat(63)).is_none());
        let made = Settings::clean("", "short", "6ghz", "");
        assert!(mistake(&made.ssid, &made.password).is_none() && made.password.len() == 10 && made.band == "auto");
        assert_ne!(made.password, Settings::clean("", "", "", "").password);
    }

    #[test]
    fn a_file_of_the_python_shell() {
        let directory = std::env::temp_dir().join(format!("shell-hotspot-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("hotspot.json");
        fs::write(&path, "{\n \"ssid\": \"Déjà\",\n \"password\": \"pass 1234\",\n \"band\": \"a\",\n \"uuid\": \"u1\"\n}").unwrap();
        fs::write(directory.join("hotspot.tmp"), "").unwrap(); // left by a crash, readable by all
        let mut store = Store::open(path.clone());
        assert_eq!(store.settings, Settings { ssid: "Déjà".into(), password: "pass 1234".into(), band: "a".into(), uuid: "u1".into() });
        assert!(store.stored && store.settings.band_label() == "5 GHz");
        store.save(Settings { band: "bg".into(), ..store.settings.clone() }).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Store::open(path.clone()).settings, store.settings);

        fs::write(&path, "[]").unwrap();
        let store = Store::open(path);
        assert!(!store.stored && mistake(&store.settings.ssid, &store.settings.password).is_none());
        assert_eq!(fs::read_to_string(directory.join("hotspot.broken.json")).unwrap(), "[]");
        fs::remove_dir_all(directory).unwrap();
    }
}
