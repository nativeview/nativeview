//! Why a command did nothing.

use core::fmt;

use nativeview_sync::SyncError;

/// Why a command was not carried out. The document is unchanged, except after [`Self::Sync`].
#[derive(Debug, Clone, PartialEq)]
pub enum EditorError {
    /// There is no such block any more.
    UnknownBlock,
    /// The offset is behind the end of the block.
    OutOfRange {
        /// Requested offset.
        offset: usize,
        /// Length of the block in bytes.
        len: usize,
    },
    /// The block is of a kind this version does not know. It can be moved and removed, not edited.
    Locked(String),
    /// The block has no text, for example an image.
    NoText,
    /// Several versions of a passage stand there, and somebody has to choose one first.
    OpenPassage,
    /// There is no such open passage or version.
    UnknownPassage,
    /// There is no such suggestion or part of one.
    UnknownSuggestion,
    /// A suggestion, or one of its parts, that inserts no block.
    NothingToInsert,
    /// The passage consists of more pieces than one entry can name. Replace it in parts.
    PassageTooLong,
    /// A passage lies in one block.
    SeveralBlocks,
    /// The room client refused the edit.
    Sync(SyncError),
}

impl From<SyncError> for EditorError {
    fn from(error: SyncError) -> Self {
        Self::Sync(error)
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownBlock => write!(f, "the block does not exist any more"),
            Self::OutOfRange { offset, len } => {
                write!(f, "offset {offset} is behind the end of the block ({len})")
            }
            Self::Locked(kind) => write!(f, "blocks of the kind {kind:?} cannot be edited here"),
            Self::NoText => write!(f, "the block has no text"),
            Self::OpenPassage => write!(f, "several versions of a passage stand there"),
            Self::UnknownPassage => write!(f, "there is no such open passage"),
            Self::UnknownSuggestion => write!(f, "there is no such suggestion"),
            Self::NothingToInsert => write!(f, "there is nothing to insert"),
            Self::PassageTooLong => write!(f, "the passage has too many pieces"),
            Self::SeveralBlocks => write!(f, "the passage reaches over several blocks"),
            Self::Sync(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for EditorError {}
