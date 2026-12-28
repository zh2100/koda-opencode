//! Private preferences only. The provider's actual pricing and compaction policy are independent.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Thresholds {
    pub early: u64,
    pub high: u64,
    pub limit: u64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            early: 250_000,
            high: 265_000,
            limit: 272_000,
        }
    }
}

impl Thresholds {
    pub fn valid(&self) -> bool {
        self.early > 0 && self.early < self.high && self.high <= self.limit
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub delta: bool,
    pub forecast: bool,
    /// Empty provider ID is the personal fallback. Absence means automatic.
    pub rules: BTreeMap<String, Thresholds>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            delta: true,
            forecast: true,
            rules: BTreeMap::new(),
        }
    }
}

impl Preferences {
    pub fn personal(&self, provider: &str) -> Option<Thresholds> {
        self.rules
            .get(provider)
            .or_else(|| self.rules.get(""))
            .copied()
            .filter(Thresholds::valid)
    }
}
