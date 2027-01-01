//! What stood in the registry before Sweep changed it. Switching something back brings exactly that, also when the user
//! had it some way of their own.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use crate::registry::{Registry, Value};
use crate::{Ctx, fsx};

/// A key and the name of a value in it.
pub type Place = (&'static str, &'static str);

/// By place; `None`: nothing was there.
type Notes = BTreeMap<String, Option<Value>>;

fn file(ctx: &Ctx) -> PathBuf {
    ctx.dirs.root.join("registry-before.json")
}

fn load(ctx: &Ctx) -> Notes {
    std::fs::read_to_string(file(ctx)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(ctx: &Ctx, notes: &Notes) -> io::Result<()> {
    fsx::write_whole(&file(ctx), &serde_json::to_string_pretty(notes)?)
}

fn name((key, value): Place) -> String {
    format!(r"{key}\{value}")
}

/// Write down what stands there now. Nothing may be changed when this fails.
pub fn note(ctx: &Ctx, reg: &impl Registry, places: &[Place]) -> io::Result<()> {
    if places.is_empty() {
        return Ok(());
    }
    let mut notes = load(ctx);
    notes.extend(places.iter().map(|p| (name(*p), reg.value(p.0, p.1))));
    save(ctx, &notes)
}

/// What stood there; the outer `None`: nobody knows.
pub fn noted(ctx: &Ctx, place: Place) -> Option<Option<Value>> {
    load(ctx).remove(&name(place))
}

/// It is back, the next change makes a new note.
pub fn forget(ctx: &Ctx, places: &[Place]) {
    let mut notes = load(ctx);
    let many = notes.len();
    notes.retain(|k, _| !places.iter().any(|p| name(*p) == *k));
    if notes.len() != many
        && let Err(e) = save(ctx, &notes)
    {
        ctx.log(&format!("before: {e}"));
    }
}

/// Put one value the way it was, and nothing where nothing was.
pub fn put(reg: &impl Registry, (key, name): Place, value: Option<&Value>) -> io::Result<()> {
    match value {
        Some(value) => reg.set(key, name, value),
        None if reg.value(key, name).is_none() => Ok(()),
        None => reg.delete_value(key, name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::registry::MemoryRegistry;

    #[test]
    fn every_kind_of_value_comes_back() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        let places: [Place; 4] = [("HKCU\\A", "n"), ("HKCU\\A", "t"), ("HKCU\\B", "b"), ("HKCU\\B", "none")];
        let values = [Value::Number(5), Value::Text("я".into()), Value::Bytes(3, vec![1, 2])];
        for (place, value) in places.iter().zip(&values) {
            r.set(place.0, place.1, value).unwrap();
        }
        note(&c, &r, &places).unwrap();
        for place in places {
            r.set(place.0, place.1, &Value::Number(0)).unwrap();
        }
        for place in places {
            put(&r, place, noted(&c, place).unwrap().as_ref()).unwrap();
        }
        for (place, value) in places.iter().zip(&values) {
            assert_eq!(r.value(place.0, place.1).as_ref(), Some(value));
        }
        assert!(r.value(places[3].0, places[3].1).is_none());
        forget(&c, &places[..3]);
        assert!(noted(&c, places[0]).is_none() && noted(&c, places[3]) == Some(None));
        std::fs::write(file(&c), "not json").unwrap();
        assert!(noted(&c, places[3]).is_none());
    }
}
