//! The memory that the undo histories of all open documents may use together.

use serde::{Deserialize, Serialize};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
/// The automatic budget when physical memory is unknown, and the budget until
/// settings are applied.
const FALLBACK: u64 = GIB;

/// The history memory chosen in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryMemory {
    /// A quarter of the physical memory, between 512 MiB and 4 GiB.
    #[default]
    Automatic,
    Mib512,
    Gib1,
    Gib2,
    Gib4,
}

impl HistoryMemory {
    pub const ALL: [Self; 5] = [
        Self::Automatic,
        Self::Mib512,
        Self::Gib1,
        Self::Gib2,
        Self::Gib4,
    ];

    pub fn budget(self) -> HistoryBudget {
        let bytes = match self {
            Self::Automatic => automatic(openpaintr_platform::physical_memory()),
            Self::Mib512 => 512 * MIB,
            Self::Gib1 => GIB,
            Self::Gib2 => 2 * GIB,
            Self::Gib4 => 4 * GIB,
        };
        HistoryBudget {
            limit: usize::try_from(bytes).unwrap_or(usize::MAX),
        }
    }

    /// The size of a fixed choice; `None` for the automatic one.
    pub fn fixed_size(self) -> Option<&'static str> {
        match self {
            Self::Automatic => None,
            Self::Mib512 => Some("512 MiB"),
            Self::Gib1 => Some("1 GiB"),
            Self::Gib2 => Some("2 GiB"),
            Self::Gib4 => Some("4 GiB"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryBudget {
    /// Bytes shared by every document's history.
    pub limit: usize,
}

impl Default for HistoryBudget {
    fn default() -> Self {
        Self {
            limit: FALLBACK as usize,
        }
    }
}

/// A quarter of the physical memory, within bounds, or the fallback when the
/// system does not report it.
pub(crate) fn automatic(physical: Option<u64>) -> u64 {
    physical.map_or(FALLBACK, |bytes| (bytes / 4).clamp(512 * MIB, 4 * GIB))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_budget_is_a_quarter_of_memory_within_bounds() {
        assert_eq!(automatic(Some(8 * GIB)), 2 * GIB);
        assert_eq!(automatic(Some(GIB)), 512 * MIB);
        assert_eq!(automatic(Some(64 * GIB)), 4 * GIB);
        assert_eq!(automatic(None), GIB);
        assert_eq!(HistoryMemory::Mib512.budget().limit as u64, 512 * MIB);
    }
}
