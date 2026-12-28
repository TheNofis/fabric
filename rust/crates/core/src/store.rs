//! JsonFile: a state file the shell owns. Written through a temporary file; a broken one is set aside, not lost.

use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io, path::{Path, PathBuf}};

#[derive(Debug, Clone)]
pub struct JsonFile(PathBuf);

impl JsonFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The default when there is no file yet, or when it cannot be parsed (then it is kept as *.broken.json).
    pub fn load<T: DeserializeOwned + Default>(&self) -> T {
        let text = match fs::read(&self.0) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("{}: {error}", self.0.display());
                }
                return T::default();
            }
        };
        serde_json::from_slice(&text).unwrap_or_else(|error| {
            eprintln!("{}: {error}", self.0.display());
            if let Err(error) = fs::rename(&self.0, free_name(&self.0)) {
                eprintln!("{}: {error}", self.0.display());
            }
            T::default()
        })
    }

    pub fn save<T: Serialize>(&self, value: &T) -> io::Result<()> {
        if let Some(directory) = self.0.parent() {
            fs::create_dir_all(directory)?;
        }
        let temporary = self.0.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(value)?)?;
        fs::rename(temporary, &self.0)
    }
}

fn free_name(path: &Path) -> PathBuf {
    let mut name = path.with_extension("broken.json");
    let mut index = 1;
    while name.exists() {
        name = path.with_extension(format!("broken.{index}.json"));
        index += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_is_set_aside() {
        let directory = std::env::temp_dir().join(format!("shell-store-{}", std::process::id()));
        let file = JsonFile::new(directory.join("a.json"));
        assert_eq!(file.load::<Vec<u8>>(), Vec::<u8>::new());
        file.save(&vec![1u8, 2]).unwrap();
        assert_eq!(file.load::<Vec<u8>>(), [1, 2]);
        for broken in ["a.broken.json", "a.broken.1.json"] {
            fs::write(directory.join("a.json"), "{oops").unwrap();
            assert_eq!(file.load::<Vec<u8>>(), Vec::<u8>::new());
            assert_eq!(fs::read_to_string(directory.join(broken)).unwrap(), "{oops");
        }
        fs::remove_dir_all(directory).unwrap();
    }
}
