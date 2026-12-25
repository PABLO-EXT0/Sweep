//! Look-alike and blurry photos. Both are **suggestions for the user to check by
//! eye**: unlike [`crate::dupes`], nothing here proves two pictures hold the
//! same thing, so nothing from here should be preselected for removal.
//!
//! JPEG, PNG and WebP only (no HEIC). Animated, huge and broken files are skipped.

use crate::{dupes, Error, FileEntry, Result};
use image::codecs::{png::PngDecoder, webp::WebPDecoder};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{BufReader, Seek};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_SIDE: u32 = 20_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Side of the colour thumbnail that confirms a hash match.
const THUMB: u32 = 64;
const MAX_HASH_BITS: u32 = 4;
const MAX_MEAN_DIFF: u64 = 4;
const MAX_CELL_DIFF: u8 = 48;
/// Below this spread of brightness a picture is too plain to judge.
const PLAIN: f64 = 64.0;
/// A picture is blurry only if no sixteenth of it is sharper than this.
const BLURRY: f64 = 40.0;

/// Pictures that look alike. The first one is the suggested keeper (most pixels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimilarGroup {
    pub files: Vec<FileEntry>,
}

struct Picture {
    /// Upright, at most 512 pixels a side, transparency laid over grey.
    small: DynamicImage,
    width: u32,
    height: u32,
}

fn decode(path: &Path) -> Option<Picture> {
    let (file, _) = dupes::open(path).ok()?;
    let mut file = BufReader::new(file);
    let format = ImageReader::new(&mut file)
        .with_guessed_format()
        .ok()?
        .format()?;
    file.rewind().ok()?;
    let animated = match format {
        ImageFormat::Png => PngDecoder::new(&mut file).ok()?.is_apng().ok()?,
        ImageFormat::WebP => WebPDecoder::new(&mut file).ok()?.has_animation(),
        ImageFormat::Jpeg => false,
        _ => return None,
    };
    if animated {
        return None;
    }
    file.rewind().ok()?;
    let mut reader = ImageReader::with_format(file, format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > MAX_BYTES {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let full = DynamicImage::from_decoder(decoder).ok()?;
    let (mut width, mut height) = (full.width(), full.height());
    let mut small = if width.max(height) > 512 {
        full.thumbnail(512, 512)
    } else {
        full
    };
    if let Some(o) = orientation {
        let landscape = small.width() > small.height();
        small.apply_orientation(o);
        if landscape != (small.width() > small.height()) {
            std::mem::swap(&mut width, &mut height);
        }
    }
    if small.color().has_alpha() {
        let mut rgba = small.into_rgba8();
        for p in rgba.pixels_mut() {
            let a = p[3] as u32;
            for c in 0..3 {
                p[c] = ((p[c] as u32 * a + 128 * (255 - a)) / 255) as u8;
            }
            p[3] = 255;
        }
        small = DynamicImage::ImageRgba8(rgba);
    }
    Some(Picture {
        small,
        width,
        height,
    })
}

/// Decodes each unchanged photo once and keeps what `look` makes of it.
fn each<T>(
    files: &[FileEntry],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
    look: impl Fn(Picture) -> Option<T>,
) -> Result<Vec<(FileEntry, T)>> {
    let photos: Vec<&FileEntry> = files
        .iter()
        .filter(|f| {
            let ext = f
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            ["jpg", "jpeg", "png", "webp"]
                .iter()
                .any(|x| ext.eq_ignore_ascii_case(x))
        })
        .collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (n, f) in photos.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if dupes::unchanged(f).is_some_and(|m| seen.insert((m.dev(), m.ino()))) {
            // A decoder that panics on a broken file only loses that file.
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                decode(&f.path).and_then(&look)
            }));
            if let Ok(Some(t)) = found {
                out.push(((*f).clone(), t));
            }
        }
        progress(n as u64 + 1, photos.len() as u64);
    }
    Ok(out)
}

fn variance(values: impl Iterator<Item = f64>) -> f64 {
    let (mut n, mut sum, mut squares) = (0.0, 0.0, 0.0);
    for v in values {
        n += 1.0;
        sum += v;
        squares += v * v;
    }
    if n == 0.0 {
        0.0
    } else {
        squares / n - (sum / n) * (sum / n)
    }
}

struct Print {
    hash: u64,
    thumb: Vec<u8>,
    shape: f64,
    pixels: u64,
}

fn print(p: Picture) -> Option<Print> {
    if variance(p.small.to_luma8().iter().map(|&v| v as f64)) < PLAIN {
        return None;
    }
    // dHash: is each cell of a 9x8 greyscale brighter than its neighbour?
    let grey = p.small.thumbnail_exact(9, 8).to_luma8();
    let mut hash = 0;
    for y in 0..8 {
        for x in 0..8 {
            hash = hash << 1 | u64::from(grey.get_pixel(x, y)[0] > grey.get_pixel(x + 1, y)[0]);
        }
    }
    Some(Print {
        hash,
        thumb: p.small.thumbnail_exact(THUMB, THUMB).to_rgb8().into_raw(),
        shape: p.width as f64 / p.height as f64,
        pixels: p.width as u64 * p.height as u64,
    })
}

fn close(a: &Print, b: &Print) -> bool {
    if (a.hash ^ b.hash).count_ones() > MAX_HASH_BITS || (a.shape / b.shape - 1.0).abs() > 0.02 {
        return false;
    }
    let (mut sum, mut worst) = (0u64, 0);
    for (x, y) in a.thumb.iter().zip(&b.thumb) {
        let d = x.abs_diff(*y);
        sum += d as u64;
        worst = worst.max(d);
    }
    sum <= MAX_MEAN_DIFF * a.thumb.len() as u64 && worst <= MAX_CELL_DIFF
}

/// Groups of look-alike photos. Every member is close to the group's first one,
/// so a chain of small differences never joins unlike pictures.
pub fn similar(
    files: &[FileEntry],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<SimilarGroup>> {
    let mut prints = each(files, cancel, progress, print)?;
    prints.sort_by(|(a, x), (b, y)| {
        (y.pixels, b.size, a.modified, &a.path).cmp(&(x.pixels, a.size, b.modified, &b.path))
    });
    let mut groups: Vec<(Print, Vec<FileEntry>)> = Vec::new();
    for (file, print) in prints {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match groups.iter_mut().find(|(head, _)| close(head, &print)) {
            Some((_, members)) => members.push(file),
            None => groups.push((print, vec![file])),
        }
    }
    let mut out: Vec<SimilarGroup> = groups
        .into_iter()
        .filter(|(_, f)| f.len() > 1)
        .map(|(_, files)| SimilarGroup { files })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.files[1..].iter().map(|f| f.size).sum::<u64>()));
    Ok(out)
}

/// The Laplacian variance of the sharpest of 4x4 tiles, so that a sharp subject
/// on a soft background counts as sharp.
fn sharpness(p: Picture) -> Option<f64> {
    let g = p.small.to_luma8();
    let (w, h) = g.dimensions();
    if w.max(h) < 256 || w.min(h) < 16 || variance(g.iter().map(|&v| v as f64)) < PLAIN {
        return None;
    }
    let at = |x: u32, y: u32| g.get_pixel(x, y)[0] as f64;
    let mut best: f64 = 0.0;
    for ty in 0..4 {
        for tx in 0..4 {
            let xs = (tx * w / 4).max(1)..((tx + 1) * w / 4).min(w - 1);
            let ys = (ty * h / 4).max(1)..((ty + 1) * h / 4).min(h - 1);
            best = best.max(variance(ys.flat_map(|y| {
                xs.clone().map(move |x| {
                    at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y)
                })
            })));
        }
    }
    Some(best)
}

/// Photos with no sharp part, blurriest first.
pub fn blurry(
    files: &[FileEntry],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Vec<FileEntry>> {
    let mut found = each(files, cancel, progress, |p| {
        sharpness(p).filter(|&s| s < BLURRY)
    })?;
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok(found.into_iter().map(|(f, _)| f).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use image::{imageops, Rgb, RgbImage};

    /// A made-up scene of hard-edged blocks, different for every seed.
    fn scene(seed: u32) -> RgbImage {
        RgbImage::from_fn(640, 480, |x, y| {
            let mut v = (x / 80 + 17 * (y / 80) + 1001 * seed).wrapping_mul(2_654_435_761);
            v ^= v >> 15;
            Rgb([v as u8, (v >> 8) as u8, (v >> 16) as u8])
        })
    }

    fn save(dir: &Path, name: &str, img: &RgbImage) -> FileEntry {
        let path = dir.join(name);
        img.save(&path).unwrap();
        entry(&path)
    }

    fn entry(path: &Path) -> FileEntry {
        let m = std::fs::metadata(path).unwrap();
        FileEntry {
            path: path.into(),
            size: m.len(),
            modified: m.mtime(),
            kind: Kind::Photo,
        }
    }

    #[test]
    fn resized_and_recompressed_match_unrelated_do_not() {
        let t = tempfile::tempdir().unwrap();
        let original = save(t.path(), "a.png", &scene(1));
        let smaller = imageops::resize(&scene(1), 320, 240, imageops::FilterType::Triangle);
        let smaller = save(t.path(), "b.jpg", &smaller);
        let mut files = vec![smaller.clone(), original.clone()];
        files.extend((2..8).map(|s| save(t.path(), &format!("{s}.jpg"), &scene(s))));
        std::fs::write(t.path().join("bad.jpg"), b"\xff\xd8\xff not a picture").unwrap();
        files.push(entry(&t.path().join("bad.jpg")));
        let groups = similar(&files, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(
            groups,
            vec![SimilarGroup {
                files: vec![original, smaller]
            }]
        );
    }

    #[test]
    fn a_small_change_or_a_plain_picture_is_not_a_match() {
        let t = tempfile::tempdir().unwrap();
        let mut edited = scene(1);
        for (_, _, p) in edited
            .enumerate_pixels_mut()
            .filter(|(x, y, _)| *x < 60 && *y < 60)
        {
            p.0 = p.0.map(|c| c.wrapping_add(128));
        }
        let plain = RgbImage::from_pixel(640, 480, Rgb([9, 9, 9]));
        let files = [
            save(t.path(), "a.png", &scene(1)),
            save(t.path(), "b.png", &edited),
            save(t.path(), "c.png", &plain),
            save(t.path(), "d.png", &plain),
        ];
        assert!(similar(&files, &AtomicBool::new(false), &mut |_, _| {})
            .unwrap()
            .is_empty());
        assert!(blurry(&files[2..], &AtomicBool::new(false), &mut |_, _| {})
            .unwrap()
            .is_empty());
    }

    #[test]
    fn exif_orientation_is_applied() {
        let t = tempfile::tempdir().unwrap();
        let upright = save(t.path(), "up.png", &scene(3));
        // Stored turned left, with a tag that says to turn it right (6).
        let mut jpeg = Vec::new();
        imageops::rotate270(&scene(3))
            .write_to(&mut std::io::Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .unwrap();
        let tiff = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut tagged = vec![0xff, 0xd8, 0xff, 0xe1, 0, tiff.len() as u8 + 2];
        tagged.extend_from_slice(tiff);
        tagged.extend_from_slice(&jpeg[2..]);
        std::fs::write(t.path().join("turned.jpg"), tagged).unwrap();
        let files = [upright, entry(&t.path().join("turned.jpg"))];
        assert_eq!(
            similar(&files, &AtomicBool::new(false), &mut |_, _| {})
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn only_the_soft_picture_is_blurry() {
        let t = tempfile::tempdir().unwrap();
        let soft = save(t.path(), "soft.png", &imageops::blur(&scene(1), 8.0));
        let mut part = imageops::blur(&scene(1), 8.0);
        imageops::replace(
            &mut part,
            &imageops::crop_imm(&scene(1), 0, 0, 200, 200).to_image(),
            0,
            0,
        );
        let files = [
            save(t.path(), "sharp.png", &scene(1)),
            soft.clone(),
            save(t.path(), "part.png", &part),
        ];
        let mut last = (0, 0);
        let found = blurry(&files, &AtomicBool::new(false), &mut |d, n| last = (d, n)).unwrap();
        assert_eq!((found, last), (vec![soft], (3, 3)));
        let stop = blurry(&files, &AtomicBool::new(true), &mut |_, _| {});
        assert!(matches!(stop, Err(Error::Cancelled)));
    }
}
