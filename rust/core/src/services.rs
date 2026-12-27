//! Windows services that many PCs do not need. Before Sweep switches one off it writes down how the service started,
//! so switching it on again brings back exactly that.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use crate::host::{Host, StartType};
use crate::{Ctx, Text, fsx};

pub struct Service {
    pub name: &'static str,
    pub title: Text,
    pub hint: Text,
    /// Worth switching off only on a weak PC.
    pub weak_only: bool,
}

impl Service {
    const fn new(name: &'static str, title: Text, hint: Text, weak_only: bool) -> Self {
        Self { name, title, hint, weak_only }
    }
}

pub const SERVICES: [Service; 12] = [
    Service::new(
        "SysMain",
        Text::new("SysMain (Superfetch)", "SysMain (Superfetch)"),
        Text::new(
            "Предзагрузка программ. На старых HDD чаще мешает, на SSD не нужна",
            "Preloads programs. Hurts on old HDDs, unnecessary on SSDs",
        ),
        true,
    ),
    Service::new(
        "WSearch",
        Text::new("Индексирование поиска", "Windows Search indexing"),
        Text::new(
            "Ускоряет поиск файлов, но постоянно грузит диск на слабых ПК",
            "Speeds up file search but keeps the disk busy on weak PCs",
        ),
        true,
    ),
    Service::new(
        "XblAuthManager",
        Text::new("Xbox: вход", "Xbox: sign-in"),
        Text::new("Нужна только для игр Xbox", "Only needed for Xbox games"),
        false,
    ),
    Service::new(
        "XblGameSave",
        Text::new("Xbox: сохранения", "Xbox: game saves"),
        Text::new("Нужна только для игр Xbox", "Only needed for Xbox games"),
        false,
    ),
    Service::new(
        "XboxNetApiSvc",
        Text::new("Xbox: сеть", "Xbox: networking"),
        Text::new("Нужна только для игр Xbox", "Only needed for Xbox games"),
        false,
    ),
    Service::new(
        "XboxGipSvc",
        Text::new("Xbox: геймпад", "Xbox: controller"),
        Text::new("Нужна только для геймпада Xbox", "Only needed for an Xbox controller"),
        false,
    ),
    Service::new(
        "MapsBroker",
        Text::new("Загрузка карт", "Maps download"),
        Text::new("Офлайн-карты Windows", "Windows offline maps"),
        false,
    ),
    Service::new(
        "RetailDemo",
        Text::new("Демо-режим магазина", "Retail demo mode"),
        Text::new("Только для витринных компьютеров", "Only for display PCs in shops"),
        false,
    ),
    Service::new(
        "Fax",
        Text::new("Факс", "Fax"),
        Text::new("Если нет факса, не нужна", "Not needed without a fax machine"),
        false,
    ),
    Service::new(
        "RemoteRegistry",
        Text::new("Удалённый реестр", "Remote Registry"),
        Text::new("Правка реестра по сети. Дома не нужна", "Registry editing over the network. Not for home use"),
        false,
    ),
    Service::new(
        "WMPNetworkSvc",
        Text::new("Общий доступ Media Player", "Media Player sharing"),
        Text::new("Раздача музыки по домашней сети", "Streams music over the home network"),
        false,
    ),
    Service::new(
        "PhoneSvc",
        Text::new("Телефонная служба", "Phone service"),
        Text::new("Связь с телефоном через «Связь с Windows»", "Phone Link connection"),
        false,
    ),
];

fn file(ctx: &Ctx) -> PathBuf {
    ctx.dirs.root.join("services-backup.json")
}

/// How the services started before Sweep switched them off, by name. The format of Sweep 1.x.
fn saved(ctx: &Ctx) -> BTreeMap<String, String> {
    std::fs::read_to_string(file(ctx)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Enabled or not; `None` when this Windows has no such service.
pub fn is_enabled(host: &impl Host, name: &str) -> Option<bool> {
    host.start_type(name).map(|t| t != StartType::Disabled)
}

/// Switch a service on or off. Without the note about how it started nothing is changed.
pub fn set(ctx: &Ctx, host: &impl Host, name: &str, on: bool) -> io::Result<()> {
    let now = host.start_type(name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_string()))?;
    if on != (now == StartType::Disabled) {
        return Ok(()); // it already is
    }
    let mut notes = saved(ctx);
    let to = if on {
        let before = notes.get(name).and_then(|w| StartType::from_word(w)).filter(|t| *t != StartType::Disabled);
        before.unwrap_or(StartType::Manual)
    } else {
        notes.insert(name.to_string(), now.word().to_string());
        fsx::write_whole(&file(ctx), &serde_json::to_string(&notes)?)?;
        StartType::Disabled
    };
    host.set_start_type(name, to)?;
    if host.start_type(name) != Some(to) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{name}: the change did not stay")));
    }
    // It is set for the next start of Windows; now it only has to follow, if it can
    let followed = match to {
        StartType::Disabled => host.stop_service(name),
        StartType::Manual => Ok(()),
        _ => host.start_service(name),
    };
    if let Err(e) = followed {
        ctx.log(&format!("service {name}: {}, but until a restart it stays as it was: {e}", to.word()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::host::fake::FakeHost;

    #[test]
    fn a_service_comes_back_the_way_it_started() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        for start in [StartType::Automatic, StartType::Delayed, StartType::Manual] {
            let h = FakeHost::default().with_service("SysMain", start);
            set(&c, &h, "SysMain", false).unwrap();
            assert_eq!(is_enabled(&h, "SysMain"), Some(false));
            assert_eq!(h.said(), ["set SysMain Disabled", "stop SysMain"]);
            set(&c, &h, "SysMain", false).unwrap();
            assert!(h.said().is_empty(), "nothing to do, and the note is not written over");
            set(&c, &h, "SysMain", true).unwrap();
            assert_eq!(h.start_type("SysMain"), Some(start));
            assert_eq!(h.said().len(), if start == StartType::Manual { 1 } else { 2 });
        }
    }

    #[test]
    fn services_sweep_knows_nothing_about() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let h = FakeHost::default().with_service("Fax", StartType::Disabled);
        assert!(set(&c, &h, "NoSuch", false).is_err() && is_enabled(&h, "NoSuch").is_none());
        set(&c, &h, "Fax", true).unwrap();
        assert_eq!(h.start_type("Fax"), Some(StartType::Manual), "switched off by someone else: started when needed");
    }
}
