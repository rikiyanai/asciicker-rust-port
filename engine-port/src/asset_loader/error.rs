use thiserror::Error;

/// Shared error type for all asset loaders.
///
/// Covers XP sprite, A3D terrain, A3D world, and AKM mesh parsing errors.
#[derive(Debug, Error)]
pub enum AssetError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("too few layers: {0} (minimum 3 required)")]
    TooFewLayers(usize),

    #[error("invalid dimensions: {0}x{1}")]
    InvalidDimensions(usize, usize),

    #[error(transparent)]
    A3d(#[from] asciicker_sim::a3d::A3dError),

    #[error("not a PLY file")]
    NotPly,

    #[error("unsupported PLY format (only ASCII 1.0 supported)")]
    UnsupportedPlyFormat,

    #[error("empty file")]
    EmptyFile,

    #[error("unexpected end of file at offset {0}")]
    UnexpectedEof(usize),

    #[error("parse error: {0}")]
    Parse(String),
}
