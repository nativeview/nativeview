//! Selection of a peer in a synced text ([`SyncedSelection`]), carried in presence metadata.

use nativeview_codec::{ByteReader, CodecError, NvDecode, NvEncode, SliceWriter};
use nativeview_crdt::text::TextAnchor;

use crate::handles::{StateKey, SyncTextKey};

/// Encoded length: text key, then character id and side of both ends.
const ENCODED_LEN: usize = 8 + 2 * (16 + 1);

/// Caret or selection of a peer. Both ends stick to characters, so they are right on every
/// replica, whatever was typed in the meantime.
///
/// Use it as presence metadata by itself or as a field of the application's own metadata; it
/// implements the `minicbor` traits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncedSelection {
    /// Text the selection is in.
    pub text: SyncTextKey,
    /// Fixed end.
    pub anchor: TextAnchor,
    /// Moving end, where the caret is drawn.
    pub head: TextAnchor,
}

impl Default for SyncedSelection {
    fn default() -> Self {
        Self {
            text: SyncTextKey::from_state_key(StateKey::ZERO),
            anchor: TextAnchor::START,
            head: TextAnchor::START,
        }
    }
}

impl SyncedSelection {
    fn to_bytes(self) -> Result<[u8; ENCODED_LEN], CodecError> {
        let mut out = [0u8; ENCODED_LEN];
        let mut w = SliceWriter::new(&mut out);
        self.text.state_key().encode(&mut w)?;
        self.anchor.encode(&mut w)?;
        self.head.encode(&mut w)?;
        w.finish()?;
        Ok(out)
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let selection = Self {
            text: SyncTextKey::from_state_key(StateKey::decode(&mut r)?),
            anchor: TextAnchor::decode(&mut r)?,
            head: TextAnchor::decode(&mut r)?,
        };
        r.finish()?;
        Ok(selection)
    }
}

impl<C> minicbor::Encode<C> for SyncedSelection {
    fn encode<W: minicbor::encode::Write>(
        &self,
        e: &mut minicbor::Encoder<W>,
        _ctx: &mut C,
    ) -> Result<(), minicbor::encode::Error<W::Error>> {
        let bytes = self
            .to_bytes()
            .map_err(|_| minicbor::encode::Error::message("selection does not fit"))?;
        e.bytes(&bytes)?;
        Ok(())
    }
}

impl<'b, C> minicbor::Decode<'b, C> for SyncedSelection {
    fn decode(
        d: &mut minicbor::Decoder<'b>,
        _ctx: &mut C,
    ) -> Result<Self, minicbor::decode::Error> {
        Self::from_bytes(d.bytes()?)
            .map_err(|_| minicbor::decode::Error::message("invalid text selection"))
    }
}

crate::impl_sync_value_cbor!(SyncedSelection);
