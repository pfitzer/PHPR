//! Paths of the server (`/app/src/Cart.php` in a container) and of the project.

use std::path::{Path, PathBuf};

/// One server directory and the project directory it is the same as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    /// A directory of the server, with forward slashes: `/app`.
    pub server: String,
    /// The same directory in the project.
    pub local: PathBuf,
}

impl Mapping {
    /// The mapping that makes `local_file` the file Xdebug reports as `entry_uri`: the longest
    /// common tail of the two paths is the same file, and what lies above it is the mapping
    /// (`/app/public/index.php` and `/work/shop/public/index.php` give `/app` = `/work/shop`). When
    /// the names have nothing in common, the two files are mapped to each other.
    pub fn from_file(entry_uri: &str, local_file: &Path) -> Option<Mapping> {
        let server = file_uri_to_path(entry_uri)?;
        let parts: Vec<&str> = server.split('/').filter(|part| !part.is_empty()).collect();
        let mut local = local_file.to_path_buf();
        let mut remaining = parts.len();
        while remaining > 0
            && local.file_name().and_then(|name| name.to_str()) == Some(parts[remaining - 1])
            && local.pop()
        {
            remaining -= 1;
        }
        if remaining == parts.len() {
            return Some(Mapping {
                server,
                local: local_file.to_path_buf(),
            });
        }
        Some(Mapping {
            server: format!("/{}", parts[..remaining].join("/")),
            local,
        })
    }
}

/// The mappings of one project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathMap {
    mappings: Vec<Mapping>,
}

impl PathMap {
    /// A map made of these mappings.
    pub fn new(mappings: Vec<Mapping>) -> Self {
        Self { mappings }
    }

    /// The mappings.
    pub fn mappings(&self) -> &[Mapping] {
        &self.mappings
    }

    /// The project file for a file URI of the server; `None` when no mapping covers it.
    pub fn to_local(&self, uri: &str) -> Option<PathBuf> {
        let path = file_uri_to_path(uri)?;
        self.mappings
            .iter()
            .filter_map(|mapping| {
                let rest = strip_directory(&path, &mapping.server)?;
                Some((mapping.server.len(), mapping, rest))
            })
            .max_by_key(|(length, _, _)| *length)
            .map(|(_, mapping, rest)| {
                rest.split('/')
                    .filter(|part| !part.is_empty())
                    .fold(mapping.local.clone(), |path, part| path.join(part))
            })
    }

    /// The file URI of the server for a project file; `None` when no mapping covers it.
    pub fn to_server_uri(&self, local: &Path) -> Option<String> {
        self.mappings
            .iter()
            .filter_map(|mapping| {
                let rest = local.strip_prefix(&mapping.local).ok()?;
                Some((mapping.local.components().count(), mapping, rest))
            })
            .max_by_key(|(depth, _, _)| *depth)
            .map(|(_, mapping, rest)| {
                let mut path = mapping.server.trim_end_matches('/').to_owned();
                for part in rest.components() {
                    path.push('/');
                    path.push_str(&part.as_os_str().to_string_lossy());
                }
                path_to_file_uri(&path)
            })
    }

    /// A mapping for a session nobody configured: the longest tail of the entry script's path
    /// that exists in the project gives the server directory above it.
    pub fn suggest(entry_uri: &str, project_root: &Path) -> Option<Mapping> {
        let entry = file_uri_to_path(entry_uri)?;
        let parts: Vec<&str> = entry.split('/').filter(|part| !part.is_empty()).collect();
        for start in 1..parts.len() {
            let tail = &parts[start..];
            let candidate = tail
                .iter()
                .fold(project_root.to_path_buf(), |p, part| p.join(part));
            if candidate.is_file() {
                let server = format!("/{}", parts[..start].join("/"));
                return Some(Mapping {
                    server,
                    local: project_root.to_path_buf(),
                });
            }
        }
        None
    }
}

/// `path` below `directory` (both with forward slashes): what follows it.
fn strip_directory<'a>(path: &'a str, directory: &str) -> Option<&'a str> {
    let directory = directory.trim_end_matches('/');
    let rest = path.strip_prefix(directory)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// The path of a `file://` URI, percent-decoded, with forward slashes. A Windows drive path
/// (`file:///C:/x`) loses the leading slash.
pub fn file_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path` names a host; Xdebug sends an empty one.
    let path = rest.find('/').map(|slash| &rest[slash..])?;
    let decoded = percent_decode(path)?;
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        return Some(decoded[1..].to_owned());
    }
    Some(decoded)
}

/// The `file://` URI of a path with forward slashes, percent-encoded.
pub fn path_to_file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    if !path.starts_with('/') {
        uri.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                uri.push(char::from(byte));
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> PathMap {
        PathMap::new(vec![Mapping {
            server: "/app".into(),
            local: PathBuf::from("/work/shop"),
        }])
    }

    #[test]
    fn maps_server_files_to_project_files() {
        assert_eq!(
            map().to_local("file:///app/src/Cart.php"),
            Some(PathBuf::from("/work/shop/src/Cart.php"))
        );
        assert_eq!(
            map().to_local("file:///app"),
            Some(PathBuf::from("/work/shop"))
        );
    }

    #[test]
    fn does_not_map_a_sibling_directory() {
        assert_eq!(map().to_local("file:///application/x.php"), None);
        assert_eq!(map().to_local("file:///usr/lib/x.php"), None);
    }

    #[test]
    fn maps_project_files_to_server_uris() {
        assert_eq!(
            map()
                .to_server_uri(Path::new("/work/shop/src/Cart.php"))
                .as_deref(),
            Some("file:///app/src/Cart.php")
        );
        assert_eq!(map().to_server_uri(Path::new("/elsewhere/x.php")), None);
    }

    #[test]
    fn the_longest_mapping_wins() {
        let map = PathMap::new(vec![
            Mapping {
                server: "/app".into(),
                local: PathBuf::from("/work/shop"),
            },
            Mapping {
                server: "/app/vendor".into(),
                local: PathBuf::from("/cache/vendor"),
            },
        ]);
        assert_eq!(
            map.to_local("file:///app/vendor/a.php"),
            Some(PathBuf::from("/cache/vendor/a.php"))
        );
        assert_eq!(
            map.to_local("file:///app/b.php"),
            Some(PathBuf::from("/work/shop/b.php"))
        );
    }

    #[test]
    fn decodes_and_encodes_uris() {
        assert_eq!(
            file_uri_to_path("file:///a%20b/%C3%A4.php").as_deref(),
            Some("/a b/ä.php")
        );
        assert_eq!(
            file_uri_to_path("file:///C:/Users/x.php").as_deref(),
            Some("C:/Users/x.php")
        );
        assert_eq!(file_uri_to_path("http://x/y"), None);
        assert_eq!(file_uri_to_path("file:///a%2"), None);
        assert_eq!(path_to_file_uri("/a b/ä.php"), "file:///a%20b/%C3%A4.php");
        assert_eq!(path_to_file_uri("C:/x.php"), "file:///C:/x.php");
    }

    #[test]
    fn a_chosen_file_gives_the_mapping_above_the_common_tail() {
        let mapping = Mapping::from_file(
            "file:///app/public/index.php",
            Path::new("/work/shop/public/index.php"),
        )
        .unwrap();
        assert_eq!(
            mapping,
            Mapping {
                server: "/app".into(),
                local: PathBuf::from("/work/shop")
            }
        );
        // The whole server path can be the tail: the project root is then the root of the server.
        let mapping = Mapping::from_file(
            "file:///public/index.php",
            Path::new("/work/shop/public/index.php"),
        )
        .unwrap();
        assert_eq!(mapping.server, "/");
        assert_eq!(mapping.local, PathBuf::from("/work/shop"));
        let map = PathMap::new(vec![mapping]);
        assert_eq!(
            map.to_local("file:///public/index.php"),
            Some(PathBuf::from("/work/shop/public/index.php"))
        );
    }

    #[test]
    fn files_with_different_names_are_mapped_to_each_other() {
        let mapping = Mapping::from_file(
            "file:///app/public/index.php",
            Path::new("/work/shop/web/front.php"),
        )
        .unwrap();
        assert_eq!(mapping.server, "/app/public/index.php");
        assert_eq!(mapping.local, PathBuf::from("/work/shop/web/front.php"));
        let map = PathMap::new(vec![mapping]);
        assert_eq!(
            map.to_local("file:///app/public/index.php"),
            Some(PathBuf::from("/work/shop/web/front.php"))
        );
        assert_eq!(Mapping::from_file("http://x", Path::new("/a")), None);
    }

    #[test]
    fn suggests_a_mapping_from_the_entry_script() {
        let root = std::env::temp_dir().join(format!("phpr-debug-map-{}", std::process::id()));
        std::fs::create_dir_all(root.join("public")).unwrap();
        std::fs::write(root.join("public/index.php"), "<?php").unwrap();

        let mapping = PathMap::suggest("file:///app/public/index.php", &root).unwrap();
        assert_eq!(
            mapping,
            Mapping {
                server: "/app".into(),
                local: root.clone()
            }
        );
        assert_eq!(
            PathMap::suggest("file:///app/other/missing.php", &root),
            None
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
