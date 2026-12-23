//! What both sides must agree on before a join, and the names players may have.

use super::{Curvature, JoinRequest, Joined, ServerMessage, Snapshot, SnapshotEntity};

const HASH_CHARACTERS: usize = 64;
const CONTENT_PACK_CHARACTERS: usize = 128;
const NAME_CHARACTERS: usize = 31;
const WATER_LEVEL: f32 = 55.0;

/// Which C++ product is spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WireLayout {
    /// The runtime at the root of the C++ repository.
    Root,
    /// The runtime in its folder `numabe`, which is the one players install.
    #[default]
    Numabe,
}

impl WireLayout {
    pub fn snapshot_layout(self) -> u8 {
        match self {
            Self::Root => 10,
            Self::Numabe => 11,
        }
    }

    pub fn entity_size(self) -> usize {
        match self {
            Self::Root => 88,
            Self::Numabe => 140,
        }
    }

    /// Size of the answer to a join.
    pub fn joined_size(self) -> usize {
        match self {
            Self::Root => 464,
            Self::Numabe => 482,
        }
    }
}

/// Identity of the game content. The C++ programs compare it field by field, and refuse a client
/// that differs, although a CP437 client never uses the glyph files named here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub wire: WireLayout,
    pub version: u16,
    pub bundle_hash: String,
    pub ids_lock_hash: String,
    pub glyph_manifest_hash: String,
    pub content_pack_id: String,
    pub lut_hash: String,
    pub page_atlas_chain_hash: String,
}

impl Default for Contract {
    fn default() -> Self {
        Self::numabe()
    }
}

impl Contract {
    pub fn numabe() -> Self {
        Self {
            wire: WireLayout::Numabe,
            version: 4,
            bundle_hash: "10ad00f7eb1efe9d75870b18e5ca5913d3f4062f6cae9e672cd3ed33bb27ebbf".into(),
            ..Self::root()
        }
    }

    pub fn root() -> Self {
        Self {
            wire: WireLayout::Root,
            version: 3,
            bundle_hash: "17964649d0ca9f0be158b5e7e74a1b882821f39f7993ce75bd664b458dd9b5a3".into(),
            ids_lock_hash: "da508dc7bfd6143cdabd397dd79d25d69bff91c56baebca3d259ace2bd49d70c"
                .into(),
            glyph_manifest_hash: "077de379be107288555c7162ad737f0545fc637d43a2cf085051aed578b4aa8e"
                .into(),
            content_pack_id: "material.additive.v1".into(),
            lut_hash: "3e30dc003b408eeba866f322afd4f11fb77d1e4e46a60733ba1934fe99a835ba".into(),
            page_atlas_chain_hash:
                "12729829bc9ff316c042db3891e33591bcba00ed82fd7d192bd50c517c29d8d8".into(),
        }
    }

    /// Compares in the order of the C++ server; the first difference is the reason.
    pub fn check(&self, join: &JoinRequest) -> Result<(), RefuseReason> {
        let unterminated = join.glyph_manifest_hash.len() > HASH_CHARACTERS
            || join.content_pack_id.len() > CONTENT_PACK_CHARACTERS;
        if unterminated {
            Err(RefuseReason::GlyphManifest)
        } else if join.version != self.version {
            Err(RefuseReason::ContractVersion)
        } else if join.bundle_hash != self.bundle_hash {
            Err(RefuseReason::BundleHash)
        } else if join.ids_lock_hash != self.ids_lock_hash {
            Err(RefuseReason::IdsLockHash)
        } else if join.glyph_manifest_hash != self.glyph_manifest_hash
            || join.content_pack_id != self.content_pack_id
            || join.lut_hash != self.lut_hash
            || join.page_atlas_chain_hash != self.page_atlas_chain_hash
        {
            Err(RefuseReason::GlyphManifest)
        } else {
            Ok(())
        }
    }

    pub fn join_request(&self, name: &str, skin: &str) -> JoinRequest {
        JoinRequest {
            version: self.version,
            bundle_hash: self.bundle_hash.clone(),
            ids_lock_hash: self.ids_lock_hash.clone(),
            glyph_manifest_hash: self.glyph_manifest_hash.clone(),
            content_pack_id: self.content_pack_id.clone(),
            name: name.into(),
            lut_hash: self.lut_hash.clone(),
            page_atlas_chain_hash: self.page_atlas_chain_hash.clone(),
            skin: skin.into(),
        }
    }

    /// The answer to an accepted join. A `numabe` client leaves unless it is told how the world is
    /// curved; this port's world is flat.
    pub fn joined(&self, max_players: u8, id: u16) -> Joined {
        Joined {
            max_players,
            id,
            world_seed: 0,
            version: self.version,
            bundle_hash: self.bundle_hash.clone(),
            ids_lock_hash: self.ids_lock_hash.clone(),
            glyph_manifest_hash: self.glyph_manifest_hash.clone(),
            content_pack_id: self.content_pack_id.clone(),
            lut_hash: self.lut_hash.clone(),
            page_atlas_chain_hash: self.page_atlas_chain_hash.clone(),
            curvature: match self.wire {
                WireLayout::Root => None,
                WireLayout::Numabe => Some(Curvature {
                    present: true,
                    kind: 0,
                    kappa: 0.0,
                    anchor: [0.0, 0.0, WATER_LEVEL],
                }),
            },
        }
    }

    pub fn refusal(&self, reason: RefuseReason) -> ServerMessage {
        ServerMessage::Refused {
            reason: reason as u8,
            version: self.version,
        }
    }

    pub fn snapshot(
        &self,
        full: bool,
        seq: u16,
        tick: u32,
        entities: Vec<SnapshotEntity>,
    ) -> Snapshot {
        Snapshot {
            full,
            wire: self.wire,
            seq,
            tick,
            entities,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RefuseReason {
    ContractVersion = 1,
    BundleHash = 2,
    IdsLockHash = 3,
    SeatName = 4,
    JoinAcceptFailed = 5,
    NameInvalid = 6,
    NameDuplicate = 7,
    GlyphManifest = 8,
}

impl RefuseReason {
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => Self::ContractVersion,
            2 => Self::BundleHash,
            3 => Self::IdsLockHash,
            4 => Self::SeatName,
            5 => Self::JoinAcceptFailed,
            6 => Self::NameInvalid,
            7 => Self::NameDuplicate,
            8 => Self::GlyphManifest,
            _ => return None,
        })
    }

    /// The text of the close frame that follows the refusal.
    pub fn close_text(self) -> &'static str {
        match self {
            Self::ContractVersion => "contract_version_mismatch",
            Self::BundleHash => "bundle_hash_mismatch",
            Self::IdsLockHash => "ids_lock_hash_mismatch",
            Self::SeatName => "proof_join_name_rejected",
            Self::JoinAcceptFailed => "join_accept_failed",
            Self::NameInvalid => "name_invalid_chars",
            Self::NameDuplicate => "name_duplicate",
            Self::GlyphManifest => "glyph_manifest_mismatch",
        }
    }

    /// What to tell the player.
    pub fn explain(self) -> &'static str {
        match self {
            Self::ContractVersion => "The server runs another version of the game.",
            Self::BundleHash | Self::IdsLockHash => "The server uses other sprites.",
            Self::GlyphManifest => "The server uses other glyphs.",
            Self::SeatName => "This name is reserved.",
            Self::JoinAcceptFailed => "The server could not add another player.",
            Self::NameInvalid => "The name may only contain plain letters, digits and signs.",
            Self::NameDuplicate => "This name is already in use on the server.",
        }
    }
}

/// An empty name becomes "player"; a long one is cut.
pub fn normalize_name(raw: &str) -> String {
    if raw.is_empty() {
        "player".into()
    } else {
        raw.chars().take(NAME_CHARACTERS).collect()
    }
}

/// Whether the server accepts a normalised name: printable ASCII only.
pub fn name_is_valid(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| (0x20..=0x7E).contains(&byte))
}
