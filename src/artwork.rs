use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use iced::widget::image::Handle;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use tracing::debug;
use ureq::Agent;

use crate::error::WayplayError;

const MAX_DOWNLOAD_BYTES: u64 = 10 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);

/// Rendering style for the mini cover artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArtStyle {
    #[default]
    Vfd,
    #[allow(dead_code)] // Selectable via Fase 4 config.toml (`art_style = "color"`).
    Color,
}

impl ArtStyle {
    fn tag(self) -> &'static str {
        match self {
            Self::Vfd => "vfd",
            Self::Color => "color",
        }
    }
}

/// Returns the default artwork cache directory (`~/.cache/wayplay/art`).
pub fn default_cache_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("wayplay").join("art");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".cache")
            .join("wayplay")
            .join("art");
    }
    std::env::temp_dir().join("wayplay-art")
}

/// Loads, caches, and processes album artwork on a blocking worker thread.
pub async fn load_artwork(
    url: String,
    cache_dir: PathBuf,
    size: u32,
    radius: u32,
    style: ArtStyle,
    max_cache_mb: u64,
) -> Result<Handle, WayplayError> {
    tokio::task::spawn_blocking(move || {
        load_artwork_sync(&url, &cache_dir, size, radius, style, max_cache_mb)
    })
    .await
    .map_err(|err| WayplayError::Io(std::io::Error::other(err.to_string())))?
}

fn load_artwork_sync(
    url: &str,
    cache_dir: &Path,
    size: u32,
    radius: u32,
    style: ArtStyle,
    max_cache_mb: u64,
) -> Result<Handle, WayplayError> {
    fs::create_dir_all(cache_dir)?;

    let key = url_hash(url);
    let processed_path = cache_dir.join(format!("{key}_{size}_{}.png", style.tag()));
    if processed_path.exists()
        && let Ok(bytes) = fs::read(&processed_path)
        && let Ok(img) = image::load_from_memory(&bytes)
    {
        let rgba = img.to_rgba8();
        return Ok(Handle::from_rgba(
            rgba.width(),
            rgba.height(),
            rgba.into_raw(),
        ));
    }

    let raw_bytes = fetch_raw_bytes(url, cache_dir, &key)?;
    let decoded = image::load_from_memory(&raw_bytes)?;
    let processed = process_artwork(&decoded, size, radius, style);

    if let Err(err) = processed.save(&processed_path) {
        debug!(path = %processed_path.display(), error = %err, "failed to write processed artwork cache");
    }
    prune_cache(cache_dir, max_cache_mb.saturating_mul(1024 * 1024));

    Ok(Handle::from_rgba(
        processed.width(),
        processed.height(),
        processed.into_raw(),
    ))
}

fn fetch_raw_bytes(url: &str, cache_dir: &Path, key: &str) -> Result<Vec<u8>, WayplayError> {
    let raw_cache = cache_dir.join(format!("{key}.raw"));

    if let Some(local_path) = decode_file_url(url) {
        match fs::read(&local_path) {
            Ok(bytes) => {
                let _ = fs::write(&raw_cache, &bytes);
                return Ok(bytes);
            }
            Err(err) if raw_cache.exists() => {
                debug!(path = %local_path.display(), error = %err, "using cached copy of vanished local artwork");
                return Ok(fs::read(&raw_cache)?);
            }
            Err(err) => return Err(WayplayError::Io(err)),
        }
    }

    if url.starts_with("http://") || url.starts_with("https://") {
        if raw_cache.exists()
            && let Ok(bytes) = fs::read(&raw_cache)
        {
            return Ok(bytes);
        }

        let config = Agent::config_builder()
            .timeout_global(Some(HTTP_TIMEOUT))
            .build();
        let agent = Agent::new_with_config(config);
        let bytes = agent
            .get(url)
            .call()?
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD_BYTES)
            .read_to_vec()
            .map_err(|err| match err {
                ureq::Error::BodyExceedsLimit(_) => WayplayError::ArtworkTooLarge {
                    max_bytes: MAX_DOWNLOAD_BYTES as usize,
                },
                other => WayplayError::Http(other),
            })?;
        let _ = fs::write(&raw_cache, &bytes);
        return Ok(bytes);
    }

    Err(WayplayError::UnsupportedArtUrl(url.to_string()))
}

/// Decodes a `file://` URI into a filesystem `PathBuf`.
pub fn decode_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path_str = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_str.starts_with('/') {
        return None;
    }
    Some(PathBuf::from(percent_decode(path_str)))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resizes, optionally applies VFD duotone pixelation, and rounds corners.
pub fn process_artwork(img: &DynamicImage, size: u32, radius: u32, style: ArtStyle) -> RgbaImage {
    let size = size.max(16);
    let mut rgba = match style {
        ArtStyle::Vfd => {
            // Downsample to a crisp 36x36 VFD pixel grid, then upscale nearest-neighbor.
            let grid = (size / 2).max(16);
            let small = img
                .resize_to_fill(grid, grid, FilterType::Triangle)
                .to_rgba8();
            let vfd_small = apply_vfd_duotone(&small);
            DynamicImage::ImageRgba8(vfd_small)
                .resize_exact(size, size, FilterType::Nearest)
                .to_rgba8()
        }
        ArtStyle::Color => img
            .resize_to_fill(size, size, FilterType::Triangle)
            .to_rgba8(),
    };

    apply_vfd_frame(&mut rgba, style);
    if radius > 0 {
        round_corners(&mut rgba, radius as f32);
    }
    rgba
}

fn apply_vfd_duotone(src: &RgbaImage) -> RgbaImage {
    // VFD phosphor ramp: #000808 -> #0b2b29 -> #39968c -> #70f4e4
    const RAMP: [(f32, [u8; 3]); 4] = [
        (0.00, [0x00, 0x08, 0x08]),
        (0.24, [0x0b, 0x2b, 0x29]),
        (0.58, [0x39, 0x96, 0x8c]),
        (1.00, [0x70, 0xf4, 0xe4]),
    ];

    let mut out = src.clone();
    for (x, y, px) in out.enumerate_pixels_mut() {
        let luma =
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                / 255.0;
        // Lift midtones with gamma < 1 so dark album covers remain legible on VFD.
        let lifted = luma.powf(0.72);
        // Subtle ordered 2x2 Bayer dither for authentic retro VFD contrast.
        let bayer = match ((x & 1), (y & 1)) {
            (0, 0) => -0.05,
            (1, 0) => 0.04,
            (0, 1) => 0.05,
            _ => -0.04,
        };
        let t = (lifted * 1.12 + bayer).clamp(0.0, 1.0);
        let quantized = (t * 5.0).round() / 5.0;
        let rgb = sample_ramp(&RAMP, quantized);
        px[0] = rgb[0];
        px[1] = rgb[1];
        px[2] = rgb[2];
        px[3] = 255;
    }
    out
}

fn sample_ramp(ramp: &[(f32, [u8; 3]); 4], t: f32) -> [u8; 3] {
    for win in ramp.windows(2) {
        let (t0, c0) = win[0];
        let (t1, c1) = win[1];
        if t <= t1 {
            let u = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            return [
                (f32::from(c0[0]) + (f32::from(c1[0]) - f32::from(c0[0])) * u).round() as u8,
                (f32::from(c0[1]) + (f32::from(c1[1]) - f32::from(c0[1])) * u).round() as u8,
                (f32::from(c0[2]) + (f32::from(c1[2]) - f32::from(c0[2])) * u).round() as u8,
            ];
        }
    }
    ramp[3].1
}

fn apply_vfd_frame(img: &mut RgbaImage, style: ArtStyle) {
    let w = img.width();
    let h = img.height();
    let border = match style {
        ArtStyle::Vfd => [0x2d, 0x7a, 0x72, 255],
        ArtStyle::Color => [0x70, 0xf4, 0xe4, 220],
    };
    for x in 0..w {
        img.put_pixel(x, 0, image::Rgba(border));
        img.put_pixel(x, h - 1, image::Rgba(border));
    }
    for y in 0..h {
        img.put_pixel(0, y, image::Rgba(border));
        img.put_pixel(w - 1, y, image::Rgba(border));
    }
}

fn round_corners(img: &mut RgbaImage, radius: f32) {
    let w = img.width() as f32;
    let h = img.height() as f32;
    let r = radius.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return;
    }

    for (x, y, px) in img.enumerate_pixels_mut() {
        let fx = x as f32 + 0.5;
        let fy = y as f32 + 0.5;
        let dx = if fx < r {
            r - fx
        } else if fx > w - r {
            fx - (w - r)
        } else {
            0.0
        };
        let dy = if fy < r {
            r - fy
        } else if fy > h - r {
            fy - (h - r)
        } else {
            0.0
        };
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > r + 0.5 {
            px[3] = 0;
        } else if dist > r - 0.5 {
            let alpha = ((r + 0.5 - dist) * f32::from(px[3])).round() as u8;
            px[3] = alpha;
        }
    }
}

fn url_hash(url: &str) -> String {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn prune_cache(cache_dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((e.path(), meta.len(), modified))
        })
        .collect();

    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= max_bytes {
        return;
    }

    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_percent_encoded_file_urls() {
        assert_eq!(
            decode_file_url("file:///tmp/cover%20art.png"),
            Some(PathBuf::from("/tmp/cover art.png"))
        );
        assert_eq!(
            decode_file_url("file://localhost/tmp/test.jpg"),
            Some(PathBuf::from("/tmp/test.jpg"))
        );
        assert_eq!(decode_file_url("https://example.com/a.jpg"), None);
    }

    #[test]
    fn processes_vfd_duotone_and_corners() {
        let raw = RgbaImage::from_fn(32, 32, |x, _| {
            let v = (x * 8).min(255) as u8;
            image::Rgba([v, v, v, 255])
        });
        let out = process_artwork(&DynamicImage::ImageRgba8(raw), 72, 4, ArtStyle::Vfd);
        assert_eq!(out.width(), 72);
        assert_eq!(out.height(), 72);
        // Corner pixel should be transparent after rounding.
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        // Center pixel should be opaque and VFD-tinted (cyan dominant: G >= R, B >= R).
        let center = out.get_pixel(36, 36);
        assert_eq!(center[3], 255);
        assert!(center[1] >= center[0] && center[2] >= center[0]);
    }
}
