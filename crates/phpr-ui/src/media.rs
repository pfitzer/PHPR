//! Image files: which files are shown as images, what is known about them without decoding them,
//! and the zoom of the image viewer.

use std::io::Read as _;
use std::path::Path;

use phpr_project::{FileError, FileStamp, LoadedFile, read_file};

/// The extensions that the image viewer opens (those of PhpStorm's `Image` and `SVG` types that
/// the toolkit can draw).
const EXTENSIONS: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "svg", "tif",
];

/// The size of an SVG that names none.
const DEFAULT_SVG_SIZE: (u32, u32) = (512, 512);

/// The zoom steps of `Zoom In` and `Zoom Out`.
const STEPS: [f32; 17] = [
    0.05, 0.1, 0.125, 0.25, 0.33, 0.5, 0.66, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0,
];

/// Whether the file is opened in the image viewer.
pub(crate) fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// What is known about an image file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageInfo {
    /// `PNG`, `SVG`, ...
    pub(crate) format: String,
    /// Width and height in pixels; `None` if the header could not be read.
    pub(crate) size: Option<(u32, u32)>,
    /// The size of the file in bytes.
    pub(crate) bytes: u64,
}

impl ImageInfo {
    /// Reads the header of the file (not the pixels).
    pub(crate) fn read(path: &Path) -> ImageInfo {
        let format = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_uppercase())
            .map(|extension| {
                if extension == "JPEG" {
                    "JPG".to_owned()
                } else {
                    extension
                }
            })
            .unwrap_or_default();
        let bytes = std::fs::metadata(path).map_or(0, |metadata| metadata.len());
        let size = if format == "SVG" {
            // Only the start of the file names the size.
            let mut head = Vec::new();
            std::fs::File::open(path)
                .and_then(|file| file.take(8192).read_to_end(&mut head))
                .ok()
                .map(|_| svg_size(&String::from_utf8_lossy(&head)).unwrap_or(DEFAULT_SVG_SIZE))
        } else {
            imagesize::size(path).ok().and_then(|size| {
                Some((
                    u32::try_from(size.width).ok()?,
                    u32::try_from(size.height).ok()?,
                ))
            })
        };
        ImageInfo {
            format,
            size,
            bytes,
        }
    }

    /// The line of the viewer, as PhpStorm words it (`image.info`): `1920x1080 PNG 245 KB`.
    pub(crate) fn text(&self) -> String {
        let size = self.size.map_or_else(
            || "Unknown size".to_owned(),
            |(width, height)| format!("{width}x{height}"),
        );
        format!("{size} {} {}", self.format, file_size(self.bytes))
    }
}

/// `512 B`, `245 KB`, `1.5 MB`.
pub(crate) fn file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// The size an SVG names: its `viewBox`, else `width` and `height` in pixels.
fn svg_size(text: &str) -> Option<(u32, u32)> {
    let head: String = text.chars().take(4096).collect();
    let start = head.find("<svg")?;
    let tag = &head[start
        ..head[start..]
            .find('>')
            .map_or(head.len(), |end| start + end)];
    let attribute = |name: &str| -> Option<String> {
        let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let rest = &tag[at..];
        Some(rest[..rest.find('"')?].to_owned())
    };
    let number = |text: &str| -> Option<u32> {
        let digits: String = text
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let value: f32 = digits.parse().ok()?;
        (value >= 1.0).then_some(value.round() as u32)
    };
    if let (Some(width), Some(height)) = (
        attribute("width").and_then(|w| number(&w)),
        attribute("height").and_then(|h| number(&h)),
    ) && !attribute("width").is_some_and(|w| w.trim().ends_with('%'))
    {
        return Some((width, height));
    }
    let view_box = attribute("viewBox")?;
    let parts: Vec<&str> = view_box
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .collect();
    match parts.as_slice() {
        [_, _, width, height] => Some((number(width)?, number(height)?)),
        _ => None,
    }
}

/// Whether the file holds bytes that no text has: a NUL in its first 8 KB. Such a file is not
/// opened as text (PhpStorm opens it with another program or says it is not supported).
pub(crate) fn is_binary(path: &Path) -> bool {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(8192).read_to_end(&mut head))
        .is_ok()
        && head.contains(&0)
        // UTF-16 text has NULs too; its byte order mark tells it apart.
        && !(head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]))
}

/// Reads a file for the editor: an image is not read (the viewer draws it from the disk), so the
/// text is empty and the file read-only, and so is a binary file; everything else as
/// [`read_file`].
///
/// # Errors
/// If the file cannot be read.
pub(crate) fn read_for_editor(path: &Path) -> Result<LoadedFile, FileError> {
    if !is_image(path) && !is_binary(path) {
        return read_file(path);
    }
    // The file has to exist; its content is not needed.
    std::fs::metadata(path).map_err(|source| FileError::Io {
        path: path.to_owned(),
        source,
    })?;
    Ok(LoadedFile {
        text: String::new(),
        encoding: phpr_project::FileEncoding::UTF8,
        read_only: true,
        stamp: FileStamp::of(path),
        lossy: false,
    })
}

/// How the image is scaled in the viewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Zoom {
    /// As large as fits the viewer, never larger than the image itself.
    Fit,
    /// A factor of the image's size (1.0 is the actual size).
    Factor(f32),
}

impl Zoom {
    /// The factor when the image is `image` pixels wide and the viewer `available` wide.
    pub(crate) fn factor(self, image: f32, available: f32) -> f32 {
        match self {
            Zoom::Factor(factor) => factor,
            Zoom::Fit if image <= 0.0 => 1.0,
            Zoom::Fit => (available / image).min(1.0),
        }
    }

    /// The next larger step.
    pub(crate) fn zoomed_in(self, current: f32) -> Zoom {
        let next = STEPS
            .iter()
            .copied()
            .find(|step| *step > current * 1.001)
            .unwrap_or(STEPS[STEPS.len() - 1]);
        Zoom::Factor(next)
    }

    /// The next smaller step.
    pub(crate) fn zoomed_out(self, current: f32) -> Zoom {
        let next = STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < current * 0.999)
            .unwrap_or(STEPS[0]);
        Zoom::Factor(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_recognized_by_their_extension() {
        for name in [
            "a.png", "A.PNG", "b.jpeg", "c.svg", "d.webp", "e.ico", "x/y.gif",
        ] {
            assert!(is_image(Path::new(name)), "{name}");
        }
        for name in ["a.php", "png", "a.png.txt", "a.zip", ""] {
            assert!(!is_image(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn the_info_line_names_size_format_and_file_size() {
        let info = ImageInfo {
            format: "PNG".to_owned(),
            size: Some((1920, 1080)),
            bytes: 250_880,
        };
        assert_eq!(info.text(), "1920x1080 PNG 245 KB");
        let unknown = ImageInfo {
            format: "GIF".to_owned(),
            size: None,
            bytes: 12,
        };
        assert_eq!(unknown.text(), "Unknown size GIF 12 B");
        assert_eq!(file_size(1_572_864), "1.5 MB");
    }

    #[test]
    fn the_header_of_a_png_gives_the_size_without_decoding() {
        // The signature and an IHDR for 3x2 pixels; the rest of the file is not needed.
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend([0, 0, 0, 13]);
        bytes.extend(b"IHDR");
        bytes.extend([0, 0, 0, 3, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
        let path = std::env::temp_dir().join(format!("phpr-media-{}.png", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let info = ImageInfo::read(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.format, "PNG");
        assert_eq!(info.size, Some((3, 2)));
        assert_eq!(info.bytes, bytes.len() as u64);
    }

    #[test]
    fn an_svg_names_its_size_by_attributes_or_view_box() {
        assert_eq!(
            svg_size(r#"<svg xmlns="x" width="24" height="16px"></svg>"#),
            Some((24, 16))
        );
        assert_eq!(
            svg_size(r#"<?xml version="1.0"?><svg viewBox="0 0 100 50.5">"#),
            Some((100, 51))
        );
        // A percentage says nothing; the view box does.
        assert_eq!(
            svg_size(r#"<svg width="100%" height="100%" viewBox="0 0 8 4">"#),
            Some((8, 4))
        );
        assert_eq!(svg_size("<svg></svg>"), None);
        assert_eq!(svg_size("no svg here"), None);
    }

    #[test]
    fn an_image_is_not_read_as_text() {
        let path = std::env::temp_dir().join(format!("phpr-media-text-{}.png", std::process::id()));
        std::fs::write(&path, [0x89, b'P', b'N', b'G', 0xFF, 0xFE]).unwrap();
        let file = read_for_editor(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(file.text.is_empty());
        assert!(file.read_only);
    }

    #[test]
    fn a_file_with_nul_bytes_is_binary_unless_it_is_utf16_text() {
        let dir = std::env::temp_dir().join(format!("phpr-media-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        assert!(is_binary(&write("a.bin", b"MZ\0\0data")));
        assert!(!is_binary(&write("a.txt", b"plain text")));
        assert!(!is_binary(&write("u.txt", &[0xFF, 0xFE, b'a', 0, b'b', 0])));
        assert!(!is_binary(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fit_shrinks_but_never_enlarges() {
        assert_eq!(Zoom::Fit.factor(1000.0, 500.0), 0.5);
        assert_eq!(Zoom::Fit.factor(100.0, 500.0), 1.0);
        assert_eq!(Zoom::Factor(2.0).factor(100.0, 50.0), 2.0);
    }

    #[test]
    fn zooming_steps_through_the_table_and_stops_at_its_ends() {
        assert_eq!(Zoom::Fit.zoomed_in(1.0), Zoom::Factor(1.5));
        assert_eq!(Zoom::Fit.zoomed_out(1.0), Zoom::Factor(0.75));
        // From a factor between two steps the next one in the direction is taken.
        assert_eq!(Zoom::Fit.zoomed_in(0.4), Zoom::Factor(0.5));
        assert_eq!(Zoom::Fit.zoomed_out(0.4), Zoom::Factor(0.33));
        assert_eq!(Zoom::Fit.zoomed_in(16.0), Zoom::Factor(16.0));
        assert_eq!(Zoom::Fit.zoomed_out(0.05), Zoom::Factor(0.05));
    }
}
