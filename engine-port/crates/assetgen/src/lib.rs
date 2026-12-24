//! `asset_generator`: a console wizard that turns a picture, a sprite sheet or a Blender scene into
//! a sprite sheet of the game (.xp). Ported from `scripts/pipeline/console_tui.py` and the stages
//! it runs. The wizard only fills a [`pipeline::Job`]; everything else works without a console.

pub mod background;
pub mod blender;
pub mod gates;
pub mod glyphs;
pub mod normalize;
pub mod picture;
pub mod pipeline;
pub mod structures;
pub mod subcell;
pub mod template;
pub mod trace;
pub mod wizard;
pub mod xp;

/// Why a run stops: the text for the user.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

/// `Err` with a formatted text.
macro_rules! fail {
    ($($text:tt)*) => { return Err($crate::Error(format!($($text)*))) };
}
pub(crate) use fail;

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// The error of a file operation, with the name of the file.
pub(crate) fn at<E: std::fmt::Display>(path: &std::path::Path) -> impl Fn(E) -> Error {
    move |error| Error(format!("{}: {error}", path.display()))
}
