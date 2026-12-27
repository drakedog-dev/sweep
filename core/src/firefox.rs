//! Browsing history of Firefox and its relatives.
//!
//! Firefox keeps history and bookmarks in one database, `places.sqlite`, so the file cannot simply be moved away.
//! Sweep saves a full copy in quarantine and then deletes only the visits and the pages that are not bookmarked.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::keep::Keep;
use crate::wild::Pattern;
use crate::{Ctx, fsx, quarantine, sys};

pub const PROCESSES: [&str; 3] = ["firefox.exe", "librewolf.exe", "waterfox.exe"];

/// Every history database on this PC.
pub fn databases(ctx: &Ctx) -> Vec<PathBuf> {
    let keep = Keep::load(ctx);
    [r"Mozilla\Firefox", "LibreWolf", "Waterfox"]
        .iter()
        .map(|b| Pattern::new(&ctx.env.app_data, format!(r"{b}\Profiles\*\places.sqlite")))
        .filter(Pattern::is_safe)
        .flat_map(|p| p.expand())
        .filter(|db| !keep.has(db))
        .collect()
}

pub fn is_running() -> bool {
    let names = sys::process_names();
    PROCESSES.iter().any(|p| names.contains(*p))
}

fn size_with_journal(db: &Path) -> u64 {
    let mut wal = db.as_os_str().to_os_string();
    wal.push("-wal");
    fsx::size(db) + fsx::size(Path::new(&wal))
}

/// Remove the history from one database, keeping the bookmarks. The copy goes to `session` first; without it
/// nothing is deleted. Returns the bytes freed.
pub fn clean(ctx: &Ctx, db: &Path, session: &str) -> Result<u64, Box<dyn std::error::Error>> {
    let before = size_with_journal(db);
    let home = ctx.dirs.quarantine.join(session);
    let folder = home.join("history").join("firefox");
    std::fs::create_dir_all(&folder)?;
    let profile = db.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
    let copy = folder.join(format!("{profile}_places.sqlite"));
    if let Err(e) = copy_and_empty(db, &copy) {
        // The copy is not needed when the database did not change
        fsx::remove(&copy)?;
        return Err(e.into());
    }
    quarantine::note(&home, &copy, db)?;
    Ok(before.saturating_sub(size_with_journal(db)))
}

fn copy_and_empty(db: &Path, copy: &Path) -> rusqlite::Result<()> {
    let mut con = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    con.busy_timeout(Duration::from_secs(1))?;
    // Fails at once while the browser holds the database
    con.execute_batch("BEGIN EXCLUSIVE; COMMIT")?;
    con.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
    let tables: Vec<String> = tx
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let has = |t: &str| tables.iter().any(|x| x == t);
    for t in ["moz_historyvisits", "moz_inputhistory", "moz_places_metadata", "moz_places_metadata_search_queries"] {
        if has(t) {
            tx.execute(&format!("DELETE FROM {t}"), [])?;
        }
    }
    if has("moz_places") {
        // Pages something else still points to stay: bookmarks, search keywords, notes
        let mut keep = String::new();
        for (table, column) in [("moz_bookmarks", "fk"), ("moz_keywords", "place_id"), ("moz_annos", "place_id")] {
            if has(table) {
                keep += &format!(" AND id NOT IN (SELECT {column} FROM {table} WHERE {column} IS NOT NULL)");
            }
        }
        // Without a table of bookmarks this is not a database Sweep knows: better to leave it alone
        if !has("moz_bookmarks") {
            return Err(rusqlite::Error::InvalidParameterName("moz_bookmarks is missing".into()));
        }
        tx.execute(&format!("DELETE FROM moz_places WHERE 1{keep}"), [])?;
        tx.execute("UPDATE moz_places SET visit_count = 0, last_visit_date = NULL", [])?;
        if has("moz_origins") {
            let used = "SELECT origin_id FROM moz_places WHERE origin_id IS NOT NULL";
            tx.execute(&format!("DELETE FROM moz_origins WHERE id NOT IN ({used})"), [])?;
        }
    }
    tx.commit()?;
    // Only gives the space back; the history is already gone, so a failure here changes nothing for the user
    let _ = con.execute_batch("VACUUM");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Env, quarantine::new_session};

    fn count(db: &Path, table: &str) -> i64 {
        let con = Connection::open(db).unwrap();
        con.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    pub fn sample(db: &Path) {
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let con = Connection::open(db).unwrap();
        con.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE moz_origins (id INTEGER PRIMARY KEY, host TEXT);
             CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER, last_visit_date INTEGER,
                                      origin_id INTEGER REFERENCES moz_origins(id));
             CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, place_id INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, fk INTEGER, title TEXT);
             INSERT INTO moz_origins VALUES (1,'a.com'),(2,'bm.com');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
             INSERT INTO moz_places SELECT i, 'https://a.com/'||i, 2, 1, 1 FROM n;
             INSERT INTO moz_places VALUES (900,'https://bm.com/',3,1,2);
             INSERT INTO moz_historyvisits (place_id) SELECT id FROM moz_places;
             INSERT INTO moz_bookmarks VALUES (1,900,'bm');",
        )
        .unwrap();
    }

    #[test]
    fn history_goes_bookmarks_stay_and_all_of_it_can_return() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let db = c.env.app_data.join("Mozilla/Firefox/Profiles/abc.default/places.sqlite");
        sample(&db);
        assert_eq!(databases(&c), std::slice::from_ref(&db));
        let s = new_session(&c);
        assert!(clean(&c, &db, &s).unwrap() > 0);
        assert_eq!((count(&db, "moz_historyvisits"), count(&db, "moz_places"), count(&db, "moz_bookmarks")), (0, 1, 1));
        assert_eq!(count(&db, "moz_origins"), 1);
        assert_eq!(quarantine::restore(&c, &s).unwrap().items, 1);
        assert_eq!(count(&db, "moz_historyvisits"), 501);
    }

    #[test]
    fn an_open_or_unknown_database_is_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let db = t.path().join("p/places.sqlite");
        sample(&db);
        let browser = Connection::open(&db).unwrap();
        browser.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN IMMEDIATE").unwrap();
        let s = new_session(&c);
        assert!(clean(&c, &db, &s).is_err());
        browser.execute_batch("ROLLBACK").unwrap();
        drop(browser);
        assert_eq!(count(&db, "moz_historyvisits"), 501);
        let other = t.path().join("q/places.sqlite");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE moz_places (id INTEGER); INSERT INTO moz_places VALUES (1)")
            .unwrap();
        assert!(clean(&c, &other, &s).is_err());
        assert_eq!(count(&other, "moz_places"), 1);
        assert!(quarantine::restore(&c, &s).is_err(), "there is nothing to restore");
    }
}
