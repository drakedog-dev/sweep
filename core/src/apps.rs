//! Apps that come with Windows and that few people need. Removed for every user of the PC, and Windows is told not to
//! give them to new users; from Microsoft Store they can be installed again.

use std::collections::BTreeMap;
use std::io;

use serde::Serialize;

use crate::host::Host;
use crate::registry::{Registry, Value};
use crate::{Ctx, Text, before};

#[derive(Debug, PartialEq, Eq)]
pub struct App {
    /// The package name.
    pub id: &'static str,
    pub name: &'static str,
    pub hint: Text,
}

impl App {
    const fn new(id: &'static str, name: &'static str, hint: Text) -> Self {
        Self { id, name, hint }
    }
}

pub const APPS: [App; 35] = [
    App::new("Microsoft.XboxApp", "Xbox", Text::new("Игровой клиент Xbox", "Xbox game client")),
    App::new(
        "Microsoft.GamingApp",
        "Xbox (new)",
        Text::new("Магазин игр Xbox. Нужен для Game Pass на ПК", "Xbox game store. Needed for PC Game Pass"),
    ),
    App::new(
        "Microsoft.XboxGamingOverlay",
        "Xbox Game Bar",
        Text::new(
            "Оверлей для записи игр. Вместе с ним выключается запись игр, чтобы Windows не просила приложение для ms-gamingoverlay",
            "Game recording overlay. Game capture is switched off with it, so Windows does not ask for an app for ms-gamingoverlay",
        ),
    ),
    App::new("Microsoft.ZuneMusic", "Media Player", Text::new("Проигрыватель Microsoft", "Microsoft media player")),
    App::new(
        "Microsoft.ZuneVideo",
        "Movies & TV",
        Text::new("Видеопроигрыватель и магазин фильмов", "Video player and movie store"),
    ),
    App::new("Microsoft.BingNews", "News", Text::new("Лента новостей Microsoft", "Microsoft news feed")),
    App::new("Microsoft.BingWeather", "Weather", Text::new("Погода от MSN", "MSN weather")),
    App::new("Microsoft.BingSearch", "Bing Search", Text::new("Веб-поиск в меню Пуск", "Web search in Start menu")),
    App::new("Microsoft.GetHelp", "Get Help", Text::new("Чат с поддержкой Microsoft", "Microsoft support chat")),
    App::new("Microsoft.Getstarted", "Tips", Text::new("Приложение «Начало работы»", "Get Started app")),
    App::new(
        "Microsoft.MicrosoftSolitaireCollection",
        "Solitaire Collection",
        Text::new("Пасьянсы с рекламой", "Card games with ads"),
    ),
    App::new("Microsoft.People", "People", Text::new("Контакты Microsoft", "Microsoft contacts")),
    App::new(
        "Microsoft.MicrosoftOfficeHub",
        "Office Hub",
        Text::new("Реклама подписки Microsoft 365", "Microsoft 365 subscription promo"),
    ),
    App::new("Microsoft.SkypeApp", "Skype", Text::new("Мессенджер", "Messenger")),
    App::new(
        "Microsoft.WindowsFeedbackHub",
        "Feedback Hub",
        Text::new("Отправка отзывов в Microsoft", "Sends feedback to Microsoft"),
    ),
    App::new("Microsoft.Microsoft3DViewer", "3D Viewer", Text::new("Просмотр 3D-моделей", "3D model viewer")),
    App::new(
        "Microsoft.MixedReality.Portal",
        "Mixed Reality Portal",
        Text::new("Нужен только для VR-шлема", "Only for a VR headset"),
    ),
    App::new("Microsoft.WindowsMaps", "Maps", Text::new("Офлайн-карты Windows", "Windows offline maps")),
    App::new("Microsoft.549981C3F5F10", "Cortana", Text::new("Голосовой помощник", "Voice assistant")),
    App::new(
        "Clipchamp.Clipchamp",
        "Clipchamp",
        Text::new("Видеоредактор с подпиской", "Video editor with subscription"),
    ),
    App::new("Microsoft.Todos", "Microsoft To Do", Text::new("Список задач", "To-do list")),
    App::new("MicrosoftTeams", "Teams (personal)", Text::new("Чат Teams для дома", "Teams chat for home")),
    App::new(
        "MSTeams",
        "Teams",
        Text::new(
            "Чат Teams. Оставьте, если он нужен для работы или учёбы",
            "Teams chat. Keep it if you need it for work or school",
        ),
    ),
    App::new(
        "Microsoft.PowerAutomateDesktop",
        "Power Automate",
        Text::new("Автоматизация для бизнеса", "Business automation"),
    ),
    App::new("Microsoft.Copilot", "Copilot", Text::new("Приложение помощника Microsoft", "Microsoft assistant app")),
    App::new(
        "Microsoft.OutlookForWindows",
        "Outlook (new)",
        Text::new(
            "Почтовый клиент с рекламой. Оставьте, если читаете в нём почту",
            "Mail client with ads. Keep it if you read mail in it",
        ),
    ),
    App::new("Microsoft.MicrosoftJournal", "Journal", Text::new("Рукописные заметки", "Handwritten notes")),
    App::new("Microsoft.Whiteboard", "Whiteboard", Text::new("Доска для рисования", "Drawing board")),
    App::new("king.com.CandyCrushSaga", "Candy Crush Saga", Text::new("Игра", "Game")),
    App::new("king.com.CandyCrushSodaSaga", "Candy Crush Soda", Text::new("Игра", "Game")),
    App::new("SpotifyAB.SpotifyMusic", "Spotify", Text::new("Рекламная предустановка", "Promotional pre-install")),
    App::new("Disney.37853FC22B2CE", "Disney+", Text::new("Рекламная предустановка", "Promotional pre-install")),
    App::new("BytedancePte.Ltd.TikTok", "TikTok", Text::new("Рекламная предустановка", "Promotional pre-install")),
    App::new("Facebook.InstagramBeta", "Instagram", Text::new("Рекламная предустановка", "Promotional pre-install")),
    App::new("AmazonVideo.PrimeVideo", "Prime Video", Text::new("Рекламная предустановка", "Promotional pre-install")),
];

/// An app from the list that this PC has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Present {
    pub id: &'static str,
    /// File types and links it opens now (`.mp4`, `mailto:`): without it, Windows asks again what to open them with.
    pub opens: Vec<String>,
}

pub fn app(id: &str) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id)
}

/// Apps from the list that are installed, in its order.
pub fn present(reg: &impl Registry, host: &impl Host) -> Vec<Present> {
    let packages = host.packages();
    let mut opens = opened_by(reg);
    let here = APPS.iter().filter(|a| packages.iter().any(|p| p.eq_ignore_ascii_case(a.id)));
    here.map(|a| Present { id: a.id, opens: opens.remove(&a.id.to_lowercase()).unwrap_or_default() }).collect()
}

/// File types and links the user opens with Store apps, by lower-case package name. The choice is a ProgId, and the
/// ProgId of a Store app names its package: `Microsoft.ZuneMusic_8wekyb3d8bbwe!App`.
pub fn opened_by(reg: &impl Registry) -> BTreeMap<String, Vec<String>> {
    let files = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
    let links = r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations";
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (root, end) in [(files, ""), (links, ":")] {
        for name in reg.subkeys(root) {
            let choice = [r"UserChoiceLatest\ProgId", "UserChoiceLatest", "UserChoice"]
                .iter()
                .find_map(|k| reg.value(&format!(r"{root}\{name}\{k}"), "ProgId"));
            let Some(choice) = choice.as_ref().and_then(Value::text) else { continue };
            let model = ["HKCU", "HKLM"].iter().find_map(|hive| {
                reg.value(&format!(r"{hive}\Software\Classes\{choice}\Application"), "AppUserModelID")
            });
            if let Some((package, _)) = model.as_ref().and_then(Value::text).and_then(|m| m.split_once('_')) {
                out.entry(package.to_lowercase()).or_default().push(format!("{name}{end}"));
            }
        }
    }
    out
}

/// Without Game Bar, Windows still calls it when a game starts and asks for "an app for ms-gamingoverlay".
/// With game capture off nothing calls it.
const GAME_CAPTURE: [before::Place; 2] = [
    (r"HKCU\System\GameConfigStore", "GameDVR_Enabled"),
    (r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled"),
];

const GAME_BAR: &str = "Microsoft.XboxGamingOverlay";

/// The user has installed Game Bar again: game capture works the way it did before.
pub fn give_capture_back(ctx: &Ctx, reg: &impl Registry, host: &impl Host) {
    let notes = GAME_CAPTURE.map(|p| before::noted(ctx, p));
    if notes.iter().all(Option::is_none) || !host.packages().iter().any(|p| p.eq_ignore_ascii_case(GAME_BAR)) {
        return;
    }
    for (place, value) in GAME_CAPTURE.into_iter().zip(notes) {
        if let Some(Err(e)) = value.map(|v| before::put(reg, place, v.as_ref())) {
            ctx.log(&format!("game capture: {}: {e}", place.1));
        }
    }
    before::forget(ctx, &GAME_CAPTURE);
}

/// Remove an app from the list for every user. Fails when it is still there afterwards.
pub fn remove(ctx: &Ctx, reg: &impl Registry, host: &impl Host, id: &str) -> io::Result<()> {
    let app = app(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{id} is not on the list")))?;
    if app.id == GAME_BAR {
        let on = GAME_CAPTURE.into_iter().filter(|p| reg.value(p.0, p.1) != Some(Value::Number(0)));
        before::note(ctx, reg, &on.collect::<Vec<_>>())?;
        for (key, name) in GAME_CAPTURE {
            if let Err(e) = reg.set(key, name, &Value::Number(0)) {
                ctx.log(&format!("game capture: {name}: {e}"));
            }
        }
    }
    host.remove_package(app.id)?;
    if host.packages().iter().any(|p| p.eq_ignore_ascii_case(app.id)) {
        return Err(io::Error::other(format!("{id} is still installed")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::host::fake::FakeHost;
    use crate::registry::MemoryRegistry;

    #[test]
    fn apps_and_what_they_open() {
        let r = MemoryRegistry::default();
        let set = |key: &str, name: &str, v: &str| r.set(key, name, &Value::Text(v.into())).unwrap();
        let files = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
        set(&format!(r"{files}\.mp4\UserChoice"), "ProgId", "AppXnew");
        set(&format!(r"{files}\.mp3\UserChoiceLatest\ProgId"), "ProgId", "AppXnew");
        set(&format!(r"{files}\.mp3\UserChoice"), "ProgId", "VLC.mp3");
        set(&format!(r"{files}\.txt\OpenWithList"), "a", "notepad.exe");
        set(&format!(r"{files}\.avi\UserChoice"), "ProgId", "VLC.avi");
        let links = r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations";
        set(&format!(r"{links}\mailto\UserChoice"), "ProgId", "AppXmail");
        set(r"HKLM\Software\Classes\AppXmail\Application", "AppUserModelID", "Microsoft.OutlookForWindows_8wek!App");
        set(r"HKCU\Software\Classes\AppXnew\Application", "AppUserModelID", "Microsoft.ZuneMusic_8wek!App");

        let h =
            FakeHost::default().with_packages(&["Microsoft.ZuneMusic", "microsoft.bingnews", "Microsoft.WindowsStore"]);
        let got = present(&r, &h);
        assert_eq!(got.iter().map(|a| a.id).collect::<Vec<_>>(), ["Microsoft.ZuneMusic", "Microsoft.BingNews"]);
        assert_eq!(got[0].opens, [".mp3", ".mp4"]);
        assert_eq!(opened_by(&r)["microsoft.outlookforwindows"], ["mailto:"]);
    }

    #[test]
    fn only_apps_from_the_list_are_removed() {
        let t = tempfile::tempdir().unwrap();
        let c = Ctx::at(Env::sandbox(t.path()), t.path().join("data")).unwrap();
        let r = MemoryRegistry::default();
        let h = FakeHost::default().with_packages(&["Microsoft.WindowsStore", "Microsoft.XboxGamingOverlay"]);
        assert!(remove(&c, &r, &h, "Microsoft.WindowsStore").is_err());
        remove(&c, &r, &h, "Microsoft.XboxGamingOverlay").unwrap();
        assert_eq!(h.packages(), ["Microsoft.WindowsStore"]);
        let capture = || GAME_CAPTURE.map(|(key, name)| r.value(key, name));
        assert_eq!(capture(), [Some(Value::Number(0)), Some(Value::Number(0))]);
        give_capture_back(&c, &r, &h);
        assert!(capture()[0].is_some(), "Game Bar is not there");
        let h = h.with_packages(&["Microsoft.XboxGamingOverlay"]);
        give_capture_back(&c, &r, &h);
        assert_eq!(capture(), [None, None], "the way it was");
        let h = FakeHost { protected: vec!["Microsoft.BingNews".into()], ..h.with_packages(&["Microsoft.BingNews"]) };
        assert!(remove(&c, &r, &h, "Microsoft.BingNews").is_err());
    }
}
