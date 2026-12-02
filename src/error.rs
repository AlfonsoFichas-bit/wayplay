use thiserror::Error;

/// Domain errors produced by Wayplay subsystems.
#[derive(Debug, Error)]
pub enum WayplayError {
    #[error("D-Bus error: {0}")]
    DBus(#[from] zbus::Error),

    #[error("D-Bus FDO error: {0}")]
    Fdo(#[from] zbus::fdo::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Image decoding error: {0}")]
    Image(#[from] image::ImageError),

    #[error("HTTP error: {0}")]
    Http(#[from] ureq::Error),

    #[error("Unsupported artwork URL: {0}")]
    UnsupportedArtUrl(String),

    #[error("Artwork exceeds maximum size ({max_bytes} bytes)")]
    ArtworkTooLarge { max_bytes: usize },
}
