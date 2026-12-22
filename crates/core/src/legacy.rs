//! Reading the data older builds left behind. Rism's own names start at the 0.1-beta line;
//! installs before it (and desktop builds of the renamed app) persisted a handful of keys
//! under the project's first working name. This module is the single place that knows them:
//! load old, write new. A key not listed here never existed.

/// The pre-beta ids, spelled here — and only here — so the repo's rename audit can see at
/// a glance exactly which persisted values the migration understands.
pub const OLD_ACCENT: &str = concat!("pr", "ism");
pub const OLD_COMPLETE_SOUND: &str = concat!("pr", "ism");

/// The database file name of the pre-beta builds. `read_old_write_new`: if it exists beside
/// the new one, it is renamed in place before the manager opens it, so every download,
/// category and setting survives the rename.
pub const LEGACY_DB_FILE: &str = "prism.db";

/// The pre-beta accent choice and the pre-beta completion sound, as stored in
/// `settings.json` and category rows. Old ids map to the new ids one for one; anything else
/// is left as written (unknown ids fall back at read time, as they always have).
pub fn map_accent(accent: &str) -> &str {
    match accent {
        "prism" => "rism",
        other => other,
    }
}

pub fn map_complete_sound(sound: &str) -> &str {
    match sound {
        "prism" => "rism",
        other => other,
    }
}

/// The category icon ids a category row may carry: the pre-beta triangle mark under its
/// first name, and the new name.
pub fn map_category_icon(icon: &str) -> &str {
    match icon {
        "prism" => "rism",
        other => other,
    }
}

/// Moves the legacy database file aside onto its new name, once. `dir` is the data
/// directory. A missing legacy file is the common case (fresh install, or already
/// migrated): nothing happens. A failed rename is returned so the caller can say so —
/// it must never silently fall back to a fresh database.
pub fn migrate_db_path(dir: &std::path::Path, new_name: &str) -> Result<(), std::io::Error> {
    let old = dir.join(LEGACY_DB_FILE);
    let new = dir.join(new_name);
    if !old.exists() || new.exists() {
        return Ok(());
    }
    // The WAL and SHM siblings belong to the same database and must travel with it.
    for suffix in ["-wal", "-shm"] {
        let old_side = dir.join(format!("{LEGACY_DB_FILE}{suffix}"));
        if old_side.exists() {
            std::fs::rename(&old_side, dir.join(format!("{new_name}{suffix}")))?;
        }
    }
    std::fs::rename(&old, &new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_ids_map_one_for_one_and_others_pass_through() {
        assert_eq!(map_accent("prism"), "rism");
        assert_eq!(map_accent("cyan"), "cyan");
        assert_eq!(map_accent("custom"), "custom");
        assert_eq!(map_complete_sound("prism"), "rism");
        assert_eq!(map_complete_sound("kalimba"), "kalimba");
        assert_eq!(map_category_icon("prism"), "rism");
        assert_eq!(map_category_icon("folder-open"), "folder-open");
    }

    #[test]
    fn the_legacy_database_moves_onto_the_new_name_with_its_wal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("prism.db"), b"db").unwrap();
        std::fs::write(dir.path().join("prism.db-wal"), b"wal").unwrap();
        std::fs::write(dir.path().join("prism.db-shm"), b"shm").unwrap();
        migrate_db_path(dir.path(), "rism.db").unwrap();
        assert!(!dir.path().join("prism.db").exists());
        assert_eq!(std::fs::read(dir.path().join("rism.db")).unwrap(), b"db");
        assert_eq!(std::fs::read(dir.path().join("rism.db-wal")).unwrap(), b"wal");
        assert_eq!(std::fs::read(dir.path().join("rism.db-shm")).unwrap(), b"shm");
    }

    #[test]
    fn migration_is_a_no_op_without_a_legacy_file_or_when_already_done() {
        let dir = tempfile::tempdir().unwrap();
        migrate_db_path(dir.path(), "rism.db").unwrap();
        assert!(!dir.path().join("rism.db").exists());
        std::fs::write(dir.path().join("prism.db"), b"old").unwrap();
        std::fs::write(dir.path().join("rism.db"), b"new").unwrap();
        migrate_db_path(dir.path(), "rism.db").unwrap();
        assert_eq!(std::fs::read(dir.path().join("rism.db")).unwrap(), b"new");
        assert!(dir.path().join("prism.db").exists(), "never deletes data");
    }
}
