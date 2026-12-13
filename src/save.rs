//! Saving and loading game state (a player's stash, a base, a world) with
//! bincode. Writes go to a temporary file first and are then renamed over
//! the old one, so a crash mid-save never leaves a half-written file.

use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::io;
use std::path::Path;

const MAGIC: &[u8; 4] = b"RES1";

/// Save `value` to `path`, tagged with a `version` number of your choosing.
pub fn save<T: Serialize>(path: impl AsRef<Path>, version: u32, value: &T) -> io::Result<()> {
    let path = path.as_ref();
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let mut bytes = Vec::with_capacity(256);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&version.to_le_bytes());
    bincode::serialize_into(&mut bytes, value).map_err(io::Error::other)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, path)
}

/// Load a value saved with [`save`]; returns it with its version. Errors
/// with `InvalidData` if the file isn't a save or doesn't decode.
pub fn load<T: DeserializeOwned>(path: impl AsRef<Path>) -> io::Result<(u32, T)> {
    let bytes = fs::read(path)?;
    if bytes.len() < 8 || &bytes[..4] != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a save file"));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let value = bincode::deserialize(&bytes[8..]).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((version, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{Grid, ItemDef, ItemDefs};

    #[test]
    fn round_trip_a_stash() {
        let mut d = ItemDefs::new();
        let ammo = d.add(ItemDef::new("ammo", 1, 1).stack(60));
        let bag = d.add(ItemDef::new("bag", 2, 2).container(3, 3));
        let mut stash = Grid::new(10, 20);
        let mut b = d.make(bag, 1);
        b.contents.as_mut().unwrap().insert(&d, d.make(ammo, 45)).unwrap();
        stash.insert(&d, b).unwrap();
        let dir = std::env::temp_dir().join(format!("rust_engine_save_{}", std::process::id()));
        let path = dir.join("stash.sav");
        save(&path, 3, &stash).unwrap();
        let (v, back): (u32, Grid) = load(&path).unwrap();
        assert_eq!((v, &back), (3, &stash));
        fs::write(&path, b"junk").unwrap();
        assert_eq!(load::<Grid>(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let _ = fs::remove_dir_all(dir);
    }
}
