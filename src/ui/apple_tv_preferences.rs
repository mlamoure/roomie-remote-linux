// Only the controller/device identifier and its display name belong here.
// Pairing secrets stay in libsecret. A temporary dismissal never reaches disk.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub disabled: bool,
    hidden: BTreeMap<String, String>,
    #[serde(skip)]
    session: BTreeMap<String, String>,
}

impl Preferences {
    pub fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, path)
    }

    pub fn dismissed(&self, key: &str) -> bool {
        self.hidden.contains_key(key) || self.session.contains_key(key)
    }

    pub fn dismiss(&mut self, key: &str, name: &str, permanent: bool) {
        self.restore(key);
        let list = if permanent {
            &mut self.hidden
        } else {
            &mut self.session
        };
        list.insert(key.into(), name.into());
    }

    pub fn restore(&mut self, key: &str) {
        self.session.remove(key);
        self.hidden.remove(key);
    }

    pub fn dismissed_devices(&self) -> impl Iterator<Item = (&String, &String)> {
        self.hidden.iter().chain(&self.session)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/apple_tv_preferences.rs"]
mod tests;
