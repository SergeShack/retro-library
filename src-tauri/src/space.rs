//! How much room a console has, and what takes it up.

use crate::pull::Card;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The memory inside a console, or a card. In bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Volume {
    pub name: String,
    pub free: u64,
    /// 0 if the console does not tell.
    #[serde(default)]
    pub total: u64,
}

/// The games of one system on one volume.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Used {
    pub volume: usize,
    pub folder: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    /// When the console told, in Unix seconds.
    pub at: i64,
    /// New games go to the first one.
    pub volumes: Vec<Volume>,
    /// Empty until the card was looked at.
    pub used: Vec<Used>,
}

/// What the games on a card take up.
pub fn used(card: &Card) -> Vec<Used> {
    let mut sums: BTreeMap<(usize, &str), u64> = BTreeMap::new();
    for f in &card.files {
        *sums.entry((f.volume, f.path.split('/').next().unwrap_or(""))).or_default() += f.size;
    }
    sums.into_iter().map(|((volume, folder), bytes)| Used { volume, folder: folder.into(), bytes }).collect()
}

/// The same after games were sent or deleted, without another look: the room that went or came is theirs.
/// `games` has the bytes of those games by system.
pub fn after(mut used: Vec<Used>, before: &[Volume], now: &[Volume], games: &BTreeMap<String, u64>) -> Vec<Used> {
    if used.is_empty() || before.len() != now.len() {
        return used;
    }
    for (volume, (b, n)) in before.iter().zip(now).enumerate() {
        let change = i128::from(b.free) - i128::from(n.free);
        let at = |used: &[Used], folder: &str| used.iter().position(|u| u.volume == volume && u.folder == folder);
        // Only what is there can be deleted.
        let games: Vec<(&String, u64)> = games.iter().filter(|(f, _)| change > 0 || at(&used, f).is_some()).map(|(f, b)| (f, *b)).collect();
        let all: i128 = games.iter().map(|(_, b)| i128::from(*b)).sum();
        if change == 0 || all == 0 {
            continue;
        }
        for (folder, bytes) in games {
            let part = change * i128::from(bytes) / all;
            let i = at(&used, folder).unwrap_or_else(|| {
                used.push(Used { volume, folder: folder.clone(), bytes: 0 });
                used.len() - 1
            });
            used[i].bytes = (i128::from(used[i].bytes) + part).max(0) as u64;
        }
    }
    used.retain(|u| u.bytes > 0);
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(free: u64) -> Volume {
        Volume { name: "SD card".into(), free, total: 1000 }
    }
    fn on(volume: usize, folder: &str, bytes: u64) -> Used {
        Used { volume, folder: folder.into(), bytes }
    }
    fn games(l: &[(&str, u64)]) -> BTreeMap<String, u64> {
        l.iter().map(|(f, b)| (f.to_string(), *b)).collect()
    }

    #[test]
    fn follows_what_was_sent_and_deleted() {
        let start = vec![on(0, "SNES", 100), on(1, "SNES", 50)];
        // Sent: 30 + 10 bytes take 44 on the card.
        let sent = after(start.clone(), &[vol(500), vol(70)], &[vol(456), vol(70)], &games(&[("SNES", 30), ("PlayStation", 10)]));
        assert_eq!(sent, [on(0, "SNES", 133), on(1, "SNES", 50), on(0, "PlayStation", 11)]);
        // Deleted from the second volume. A system that is not there gives no room.
        let gone = after(sent, &[vol(456), vol(70)], &[vol(456), vol(120)], &games(&[("SNES", 1), ("PlayStation", 9)]));
        assert_eq!(gone, [on(0, "SNES", 133), on(0, "PlayStation", 11)]);
        // Before the first look nothing is known, also not in part.
        assert_eq!(after(vec![], &[vol(5)], &[vol(1)], &games(&[("SNES", 4)])), []);
        // A card was put in or taken out meanwhile.
        assert_eq!(after(start.clone(), &[vol(5)], &[vol(5), vol(1)], &games(&[("SNES", 4)])), start);
    }
}
