use gpui::{Image, ImageFormat};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub enum Icon {
    Artwork(Arc<Image>),
    Badge(&'static str),
}

pub struct Icons {
    bundled: HashMap<&'static str, Icon>,
    default: Icon,
    overrides: HashMap<String, PathBuf>,
}

fn artwork(bytes: &[u8]) -> Icon {
    Icon::Artwork(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        bytes.to_vec(),
    )))
}

impl Icons {
    pub fn load(directory: Option<&Path>) -> Self {
        let badges: HashMap<&str, &str> =
            serde_json::from_str(include_str!("../assets/icons/badges.json"))
                .expect("invalid embedded activity badges");
        let mut bundled: HashMap<_, _> = badges
            .into_iter()
            .map(|(id, text)| (id, Icon::Badge(text)))
            .collect();
        macro_rules! bundle {
            ($id:literal) => {
                bundled.insert(
                    $id,
                    artwork(include_bytes!(concat!("../assets/icons/", $id, ".svg"))),
                )
            };
        }
        bundle!("logo-appletv");
        bundle!("logo-netflix");
        bundle!("logo-plex");
        bundle!("logo-xbox");
        bundle!("logo-zidoo");
        bundle!("ch-espn");

        // Index local files once. Never interpolate controller data into a path.
        let mut overrides = HashMap::new();
        if let Some(dir) = directory {
            match fs::read_dir(dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if entry.file_type().is_ok_and(|t| t.is_file())
                            && path.extension().is_some_and(|ext| ext == "png")
                            && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                        {
                            overrides.insert(id.to_owned(), path);
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
                Err(err) => eprintln!("Cannot read activity icons: {err}"),
            }
        }
        Self {
            bundled,
            overrides,
            default: artwork(include_bytes!("../assets/icons/default.svg")),
        }
    }

    pub fn lookup(&self, id: Option<&str>) -> (&Icon, Option<&Path>) {
        let id = id.unwrap_or_default().trim();
        if id.is_empty() {
            return (&self.default, None);
        }
        (
            self.bundled.get(id).unwrap_or(&self.default),
            self.overrides.get(id).map(PathBuf::as_path),
        )
    }
}

#[cfg(test)]
#[path = "../tests/unit/icons.rs"]
mod tests;
