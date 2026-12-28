//! gcr's `sx-aes-1` (gcr/gcr-secret-exchange.c): how a password travels over the session bus. Diffie-Hellman in the
//! 1536-bit MODP group of RFC 3526, HKDF-SHA256, AES-128-CBC. Keeps it from who only listens; it proves no identities.

use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine, engine::general_purpose::STANDARD};
use crypto_bigint::{U1536, const_monty_params, modular::{ConstMontyForm, ConstMontyParams}};
use zeroize::Zeroizing;

const GROUP: &str = "[sx-aes-1]";
const BYTES: usize = 192;

const_monty_params!(Modp1536, U1536, "\
FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B\
302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE6\
49286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB9ED529077096966D\
670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF");

type Element = ConstMontyForm<Modp1536, { U1536::LIMBS }>;

pub(super) struct Exchange {
    private: Zeroizing<U1536>,
    public: String,
    /// Known once the other side sent its half.
    key: Option<Zeroizing<[u8; 16]>>,
}

impl Exchange {
    pub(super) fn new() -> Result<Self, getrandom::Error> {
        let mut private = Zeroizing::new([0; BYTES]);
        getrandom::fill(&mut *private)?;
        private[0] &= 0x7f; // below the modulus
        Ok(Self::with(&private))
    }

    fn with(private: &[u8; BYTES]) -> Self {
        let private = Zeroizing::new(U1536::from_be_slice(private));
        let public = Element::new(&U1536::from_u8(2)).pow(&private).retrieve();
        Self { private, public: STANDARD.encode(public.to_be_bytes()), key: None }
    }

    /// The other side's half. Later messages carry the same one again: the first counts, as in gcr.
    #[must_use]
    pub(super) fn receive(&mut self, message: &str) -> bool {
        if self.key.is_none() {
            self.key = public(message).map(|peer| self.derive(&peer));
        }
        self.key.is_some()
    }

    fn derive(&self, peer: &U1536) -> Zeroizing<[u8; 16]> {
        let shared = Zeroizing::new(Element::new(peer).pow(&self.private).retrieve().to_be_bytes());
        // without its leading zeros: what the installed gcr 3.41 and 4.4 do (the test has a message of each)
        let start = shared.iter().take_while(|&&byte| byte == 0).count();
        let mut key = Zeroizing::new([0; 16]);
        hkdf::Hkdf::<sha2::Sha256>::new(None, &shared[start..]).expand(&[], &mut *key).expect("16 bytes are never too many for HKDF");
        key
    }

    /// Our half, with a secret if there is one to tell. `None`: there is, but the other half has not come.
    pub(super) fn send(&self, secret: Option<&str>) -> Option<String> {
        let mut message = format!("{GROUP}\npublic={}\n", self.public);
        if let Some(secret) = secret {
            let mut iv = [0; 16];
            getrandom::fill(&mut iv).ok()?;
            let sealed = seal(self.key.as_ref()?, &iv, secret);
            message += &format!("secret={}\niv={}\n", STANDARD.encode(sealed), STANDARD.encode(iv));
        }
        Some(message)
    }
}

#[cfg(test)]
impl Exchange {
    /// The asking side's half of the protocol.
    pub(super) fn open(&self, message: &str) -> Option<String> {
        use aes::cipher::BlockDecryptMut;
        let bytes = |name| STANDARD.decode(field(message, name)?).ok();
        let iv: [u8; 16] = bytes("iv")?.try_into().ok()?;
        let plain = cbc::Decryptor::<aes::Aes128>::new((&**self.key.as_ref()?).into(), &iv.into()).decrypt_padded_vec_mut::<Pkcs7>(&bytes("secret")?).ok()?;
        String::from_utf8(plain).ok()
    }
}

fn seal(key: &[u8; 16], iv: &[u8; 16], secret: &str) -> Vec<u8> {
    cbc::Encryptor::<aes::Aes128>::new(key.into(), iv.into()).encrypt_padded_vec_mut::<Pkcs7>(secret.as_bytes())
}

/// A value of the group, from GKeyFile's text.
fn field<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = message.lines().map(str::trim).skip_while(|line| *line != GROUP).skip(1).take_while(|line| !line.starts_with('['));
    lines.find_map(|line| line.split_once('=').filter(|(key, _)| key.trim_end() == name).map(|(_, value)| value.trim_start()))
}

/// The peer's public number. 0, 1 and p-1 would make the shared secret known to everyone.
fn public(message: &str) -> Option<U1536> {
    let bytes = STANDARD.decode(field(message, "public")?).ok()?;
    let bytes = &bytes[bytes.iter().take_while(|&&byte| byte == 0).count()..];
    let mut padded = [0; BYTES];
    padded[BYTES.checked_sub(bytes.len())?..].copy_from_slice(bytes);
    let number = U1536::from_be_slice(&padded);
    let largest = Modp1536::PARAMS.modulus().as_ref().wrapping_sub(&U1536::ONE);
    (number > U1536::ONE && number < largest).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from the installed libraries (Gcr.SecretExchange from Python) with throwaway keys.
    #[test]
    fn messages_of_the_real_gcr() {
        for vector in include_str!("exchange.txt").split("\n\n") {
            let (ours, theirs) = vector.trim().split_once("\n[").unwrap();
            let mut ours = ours.lines().map(|line| line.rsplit_once(' ').unwrap().1);
            let private: Vec<u8> = ours.next().unwrap().as_bytes().chunks(2).map(|hex| u8::from_str_radix(std::str::from_utf8(hex).unwrap(), 16).unwrap()).collect();
            let mut exchange = Exchange::with(&private.try_into().unwrap());
            assert_eq!(exchange.public, ours.next().unwrap());
            let theirs = format!("[{theirs}");
            assert!(exchange.receive(&theirs));
            assert_eq!(exchange.open(&theirs).as_deref(), Some("throwaway ключ"));
        }
    }

    #[test]
    fn both_ways() {
        let (mut ours, mut theirs) = (Exchange::new().unwrap(), Exchange::new().unwrap());
        assert!(ours.send(Some("early")).is_none());
        let begin = ours.send(None).unwrap();
        assert!(theirs.receive(&begin) && ours.receive(&theirs.send(None).unwrap()));
        for secret in ["", "correct horse", "sixteen letters!"] {
            let message = ours.send(Some(secret)).unwrap();
            assert!(message.starts_with("[sx-aes-1]\n") && (secret.is_empty() || !message.contains(secret)));
            assert_eq!(theirs.open(&message).as_deref(), Some(secret));
        }
        assert_ne!(ours.send(Some("x")), ours.send(Some("x")), "a new iv each time");
    }

    #[test]
    fn bad_halves_are_refused() {
        let message = |number: &[u8]| format!("[sx-aes-1]\npublic={}\n", STANDARD.encode(number));
        let modulus = Modp1536::PARAMS.modulus().as_ref().to_be_bytes();
        let mut minus_one = modulus;
        minus_one.as_mut()[BYTES - 1] -= 1;
        let refused = ["".into(), "[other]\npublic=Ag==\n".into(), "[sx-aes-1]\npublic=!\n".into(), message(&[]), message(&[0]), message(&[1]), message(&modulus), message(&minus_one), message(&[1; BYTES + 1])];
        for text in refused {
            assert!(!Exchange::new().unwrap().receive(&text), "{text}");
        }
        assert!(Exchange::new().unwrap().receive(&message(&[0, 2])));
    }
}
