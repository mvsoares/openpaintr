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
            Self::Automatic => {
                automatic(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
            }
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

/// A quarter of `MemTotal` in the text of `/proc/meminfo`, within bounds.
pub(crate) fn automatic(meminfo: &str) -> u64 {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse::<u64>().ok())
        .map_or(FALLBACK, |kib| {
            (kib.saturating_mul(1024) / 4).clamp(512 * MIB, 4 * GIB)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automatic_budget_is_a_quarter_of_memory_within_bounds() {
        let meminfo = |gib: u64| format!("MemFree: 1 kB\nMemTotal:  {} kB\n", gib * MIB);
        assert_eq!(automatic(&meminfo(8)), 2 * GIB);
        assert_eq!(automatic(&meminfo(1)), 512 * MIB);
        assert_eq!(automatic(&meminfo(64)), 4 * GIB);
        for unreadable in ["", "MemTotal: many kB", "SwapTotal: 4 kB"] {
            assert_eq!(automatic(unreadable), GIB);
        }
        assert_eq!(HistoryMemory::Mib512.budget().limit as u64, 512 * MIB);
    }
}
