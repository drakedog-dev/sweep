//! What Windows sends to Microsoft and what it advertises, each with a switch.
//!
//! An item is "protected" when the feature is off. Windows Settings and other tools write the same choice in other
//! places, so those count too.

use serde::Serialize;

use crate::host::Host;
use crate::registry::{Registry, Value};
use crate::{Ctx, Text, before, services};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Data,
    Ads,
    Assistants,
}

/// One number in the registry.
pub struct Switch {
    pub key: &'static str,
    pub name: &'static str,
    /// With the feature off.
    pub off: u32,
    /// With the feature on; `None` means the value is not there.
    pub on: Option<u32>,
}

impl Switch {
    const fn new(key: &'static str, name: &'static str, off: u32, on: Option<u32>) -> Self {
        Self { key, name, off, on }
    }

    fn is_off(&self, reg: &impl Registry) -> bool {
        reg.value(self.key, self.name) == Some(Value::Number(self.off))
    }
}

pub struct Item {
    pub id: &'static str,
    pub group: Group,
    pub name: Text,
    /// What the feature does while it is on.
    pub hint: Text,
    pub switches: &'static [Switch],
    /// Other places where Windows Settings or other tools record the same choice. Only read.
    pub also: &'static [Switch],
    pub services: &'static [&'static str],
    pub tasks: &'static [&'static str],
}

pub const ITEMS: [Item; 17] = [
    Item {
        id: "telemetry",
        group: Group::Data,
        name: Text::new("Телеметрия и сбор диагностики", "Telemetry and diagnostics"),
        hint: Text::new(
            "Windows отправляет в Microsoft данные об использовании: служба DiagTrack и задания сбора данных",
            "Windows sends usage data to Microsoft: DiagTrack service and data collection tasks",
        ),
        switches: &[Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 0, None)],
        also: &[
            Switch::new(
                r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection",
                "AllowTelemetry",
                0,
                None,
            ),
            Switch::new(r"HKLM\SYSTEM\CurrentControlSet\Services\DiagTrack", "Start", 4, None),
        ],
        services: &["DiagTrack", "dmwappushservice"],
        tasks: &[
            r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
            r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
            r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
            r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
            r"\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector",
        ],
    },
    Item {
        id: "adid",
        group: Group::Data,
        name: Text::new("Рекламный идентификатор", "Advertising ID"),
        hint: Text::new(
            "По нему приложения показывают рекламу по вашим интересам",
            "Lets apps show ads based on your interests",
        ),
        switches: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
            "Enabled",
            0,
            Some(1),
        )],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "activity",
        group: Group::Data,
        name: Text::new("История активности", "Activity history"),
        hint: Text::new(
            "Windows запоминает, что вы открывали, и отправляет это в облако",
            "Windows records what you open and uploads it",
        ),
        switches: &[
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", 0, None),
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", 0, None),
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", 0, None),
        ],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "feedback",
        group: Group::Data,
        name: Text::new("Запросы отзывов", "Feedback prompts"),
        hint: Text::new(
            "Windows время от времени спрашивает «Как вам Windows?»",
            "Windows asks how you like it from time to time",
        ),
        switches: &[Switch::new(r"HKCU\Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0, None)],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "wer",
        group: Group::Data,
        name: Text::new("Отправка отчётов об ошибках", "Error reporting"),
        hint: Text::new("Сведения о сбоях программ уходят в Microsoft", "Crash details are sent to Microsoft"),
        switches: &[Switch::new(
            r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting",
            "Disabled",
            1,
            None,
        )],
        also: &[
            Switch::new(r"HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1, None),
            Switch::new(r"HKLM\SYSTEM\CurrentControlSet\Services\WerSvc", "Start", 4, None),
        ],
        services: &["WerSvc"],
        tasks: &[],
    },
    Item {
        id: "trackprogs",
        group: Group::Data,
        name: Text::new("Отслеживание запуска программ", "App launch tracking"),
        hint: Text::new(
            "Windows запоминает, какие программы вы запускаете, для подсказок в Пуске",
            "Windows tracks the apps you launch for Start menu suggestions",
        ),
        switches: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "Start_TrackProgs",
            0,
            Some(1),
        )],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "tips",
        group: Group::Ads,
        name: Text::new("Реклама в Пуске и уведомлениях", "Ads in Start and notifications"),
        hint: Text::new(
            "Предложения приложений, советы и тихая установка рекламных приложений",
            "App suggestions, tips and silent installs of promoted apps",
        ),
        switches: &[
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-338388Enabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-338389Enabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-353694Enabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-353696Enabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SystemPaneSuggestionsEnabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SilentInstalledAppsEnabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SoftLandingEnabled",
                0,
                Some(1),
            ),
        ],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "lockscreen",
        group: Group::Ads,
        name: Text::new("Реклама на экране блокировки", "Lock screen ads"),
        hint: Text::new(
            "Факты и советы поверх картинки экрана блокировки",
            "Fun facts and tips over the lock screen picture",
        ),
        switches: &[
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "RotatingLockScreenOverlayEnabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-338387Enabled",
                0,
                Some(1),
            ),
        ],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "welcome",
        group: Group::Ads,
        name: Text::new("Экран «Что нового» после обновлений", "What is new screen after updates"),
        hint: Text::new(
            "Приветствие и предложения Microsoft после каждого обновления",
            "Welcome screen and Microsoft offers after every update",
        ),
        switches: &[
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                "SubscribedContent-310093Enabled",
                0,
                Some(1),
            ),
            Switch::new(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
                0,
                Some(1),
            ),
        ],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "explorerads",
        group: Group::Ads,
        name: Text::new("Реклама в Проводнике", "Ads in File Explorer"),
        hint: Text::new(
            "Баннеры OneDrive и Microsoft 365 в окнах папок",
            "OneDrive and Microsoft 365 banners in folder windows",
        ),
        switches: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "ShowSyncProviderNotifications",
            0,
            Some(1),
        )],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "startrec",
        group: Group::Ads,
        name: Text::new("Рекомендации в меню Пуск (Windows 11)", "Start menu recommendations (Windows 11)"),
        hint: Text::new(
            "Раздел «Рекомендуем» подсовывает сайты и приложения",
            "The Recommended section pushes sites and apps",
        ),
        switches: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "Start_IrisRecommendations",
            0,
            Some(1),
        )],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "searchhl",
        group: Group::Ads,
        name: Text::new("Картинки и новости в строке поиска", "Search box highlights"),
        hint: Text::new(
            "В поле поиска на панели задач картинки дня и новости",
            "Daily pictures and news in the taskbar search box",
        ),
        switches: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\SearchSettings",
            "IsDynamicSearchBoxEnabled",
            0,
            Some(1),
        )],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "search",
        group: Group::Ads,
        name: Text::new("Поиск в интернете из меню Пуск", "Web search from Start menu"),
        hint: Text::new("Всё, что вы набираете в Пуске, уходит в Bing", "Everything you type in Start is sent to Bing"),
        switches: &[
            Switch::new(r"HKCU\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1, None),
            Switch::new(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0, None),
        ],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "feeds",
        group: Group::Ads,
        name: Text::new("Новости и виджеты на панели задач", "News and widgets on the taskbar"),
        hint: Text::new(
            "«Новости и интересы» в Windows 10, виджеты в Windows 11",
            "News and Interests in Windows 10, Widgets in Windows 11",
        ),
        switches: &[
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Feeds", "EnableFeeds", 0, None),
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0, None),
        ],
        also: &[
            Switch::new(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Feeds", "ShellFeedsTaskbarViewMode", 2, None),
            Switch::new(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarDa", 0, None),
        ],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "cortana",
        group: Group::Assistants,
        name: Text::new("Кортана", "Cortana"),
        hint: Text::new("Голосовой помощник Microsoft", "Microsoft voice assistant"),
        switches: &[Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Search", "AllowCortana", 0, None)],
        also: &[],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "copilot",
        group: Group::Assistants,
        name: Text::new("Copilot", "Copilot"),
        hint: Text::new("Кнопка и панель Copilot на панели задач", "Copilot button and panel on the taskbar"),
        switches: &[Switch::new(
            r"HKCU\Software\Policies\Microsoft\Windows\WindowsCopilot",
            "TurnOffWindowsCopilot",
            1,
            None,
        )],
        also: &[Switch::new(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "ShowCopilotButton",
            0,
            None,
        )],
        services: &[],
        tasks: &[],
    },
    Item {
        id: "edge",
        group: Group::Assistants,
        name: Text::new("Сбор данных браузером Edge", "Edge data collection"),
        hint: Text::new(
            "Edge отправляет в Microsoft данные о просмотре и использовании",
            "Edge sends browsing and usage data to Microsoft",
        ),
        switches: &[
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "MetricsReportingEnabled", 0, None),
            Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "PersonalizationReportingEnabled", 0, None),
        ],
        also: &[Switch::new(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "DiagnosticData", 0, None)],
        services: &[],
        tasks: &[],
    },
];

pub fn item(id: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.id == id)
}

/// The feature is off, whoever switched it off.
pub fn is_protected(item: &Item, reg: &impl Registry) -> bool {
    let off = item.switches.iter().filter(|s| s.is_off(reg)).count();
    off >= item.switches.len().div_ceil(2) || item.also.iter().any(|s| s.is_off(reg))
}

/// Switch one feature off (`protect`) or on; on means the way it was before. Nothing stops halfway: what Windows refused, or took back at once, is in
/// the answer, and the rest is done.
pub fn set(ctx: &Ctx, reg: &impl Registry, host: &impl Host, item: &Item, protect: bool) -> Vec<String> {
    let mut refused = Vec::new();
    let places: Vec<before::Place> = item.switches.iter().map(|s| (s.key, s.name)).collect();
    if protect {
        // What is off already was switched off by the user, or by Sweep, and then there is a note of what was before
        let fresh = !is_protected(item, reg);
        let old = |s: &&Switch| !s.is_off(reg) || fresh && before::noted(ctx, (s.key, s.name)).is_none();
        let old: Vec<before::Place> = item.switches.iter().filter(old).map(|s| (s.key, s.name)).collect();
        if let Err(e) = before::note(ctx, reg, &old) {
            ctx.log(&format!("privacy {}: nothing is changed, what was before cannot be written down: {e}", item.id));
            return item.switches.iter().map(|s| format!(r"{}\{}", s.key, s.name)).collect();
        }
    }
    for s in item.switches {
        let want = if protect {
            Some(Value::Number(s.off))
        } else {
            before::noted(ctx, (s.key, s.name)).unwrap_or_else(|| s.on.map(Value::Number))
        };
        let done = before::put(reg, (s.key, s.name), want.as_ref());
        let got = reg.value(s.key, s.name);
        if done.is_err() || got != want {
            // "Done" with nothing written means something, usually an antivirus, dropped the change
            ctx.log(&format!("privacy {}: {}\\{}: {done:?}, wanted {want:?}, found {got:?}", item.id, s.key, s.name));
            refused.push(format!(r"{}\{}", s.key, s.name));
        }
    }
    if !protect {
        before::forget(ctx, &places);
    }
    for name in item.services.iter().filter(|n| host.start_type(n).is_some()) {
        if let Err(e) = services::set(ctx, host, name, !protect) {
            ctx.log(&format!("privacy {}: service {name}: {e}", item.id));
            refused.push(name.to_string());
        }
    }
    for path in item.tasks.iter().filter(|t| host.task(t).is_some()) {
        if let Err(e) = host.enable_task(path, !protect) {
            ctx.log(&format!("privacy {}: task {path}: {e}", item.id));
            refused.push(path.to_string());
        }
    }
    refused
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;
    use crate::host::StartType;
    use crate::host::fake::FakeHost;
    use crate::registry::MemoryRegistry;

    fn ctx(dir: &std::path::Path) -> Ctx {
        Ctx::at(Env::sandbox(dir), dir.join("data")).unwrap()
    }

    #[test]
    fn every_item_goes_off_and_on() {
        let t = tempfile::tempdir().unwrap();
        let (c, r, h) = (ctx(t.path()), MemoryRegistry::default(), FakeHost::default());
        for item in &ITEMS {
            assert!(!is_protected(item, &r), "{} on a fresh Windows", item.id);
            assert!(set(&c, &r, &h, item, true).is_empty() && is_protected(item, &r), "{}", item.id);
            assert!(set(&c, &r, &h, item, false).is_empty() && !is_protected(item, &r), "{}", item.id);
            assert!(set(&c, &r, &h, item, false).is_empty(), "{} twice", item.id);
        }
    }

    #[test]
    fn it_comes_back_exactly_the_way_it_was() {
        let t = tempfile::tempdir().unwrap();
        let (c, r, h) = (ctx(t.path()), MemoryRegistry::default(), FakeHost::default());
        // An administrator has asked for all diagnostics, and the user for some of the tips only
        let telemetry = item("telemetry").unwrap();
        r.set(telemetry.switches[0].key, "AllowTelemetry", &Value::Number(3)).unwrap();
        let tips = item("tips").unwrap();
        r.set(tips.switches[0].key, tips.switches[0].name, &Value::Number(0)).unwrap();
        for item in [telemetry, tips] {
            let now = || item.switches.iter().map(|s| r.value(s.key, s.name)).collect::<Vec<_>>();
            let was = now();
            for _ in 0..2 {
                assert!(set(&c, &r, &h, item, true).is_empty() && is_protected(item, &r));
                assert!(set(&c, &r, &h, item, true).is_empty(), "Guard does it again");
                assert!(set(&c, &r, &h, item, false).is_empty() && !is_protected(item, &r));
            }
            assert_eq!(now(), was, "{}", item.id);
        }
        // A big update brings half of it back, Guard switches it off again
        assert!(set(&c, &r, &h, tips, true).is_empty());
        for s in &tips.switches[3..] {
            r.set(s.key, s.name, &Value::Number(1)).unwrap();
        }
        assert!(!is_protected(tips, &r));
        set(&c, &r, &h, tips, true);
        set(&c, &r, &h, tips, false);
        let one = |n: usize| r.value(tips.switches[n].key, tips.switches[n].name);
        assert_eq!((one(0), one(1), one(5)), (Some(Value::Number(0)), None, Some(Value::Number(1))));
        // Without a place for the note nothing is changed
        std::fs::remove_file(c.dirs.root.join("registry-before.json")).unwrap();
        std::fs::create_dir(c.dirs.root.join("registry-before.json.new")).unwrap();
        assert_eq!(set(&c, &r, &h, telemetry, true).len(), 1);
        assert!(!is_protected(telemetry, &r));
    }

    #[test]
    fn a_choice_made_in_windows_settings_counts() {
        let r = MemoryRegistry::default();
        let copilot = item("copilot").unwrap();
        r.set(copilot.also[0].key, copilot.also[0].name, &Value::Number(0)).unwrap();
        assert!(is_protected(copilot, &r));
        // half of the values is enough: Windows keeps adding and dropping some of them
        let tips = item("tips").unwrap();
        for s in &tips.switches[..4] {
            r.set(s.key, s.name, &Value::Number(0)).unwrap();
        }
        assert!(is_protected(tips, &r));
    }

    #[test]
    fn telemetry_takes_its_service_and_tasks_along() {
        let t = tempfile::tempdir().unwrap();
        let (c, r) = (ctx(t.path()), MemoryRegistry::default());
        let item = item("telemetry").unwrap();
        let h = FakeHost::default().with_service("DiagTrack", StartType::Automatic).with_task(item.tasks[1], "<Task/>");
        assert!(set(&c, &r, &h, item, true).is_empty());
        assert_eq!(h.start_type("DiagTrack"), Some(StartType::Disabled));
        assert_eq!(
            h.said().last().unwrap(),
            &format!("disable {}", item.tasks[1]),
            "tasks that are not there are skipped"
        );
        assert!(set(&c, &r, &h, item, false).is_empty());
        assert_eq!(h.start_type("DiagTrack"), Some(StartType::Automatic), "back the way it was");

        let h = FakeHost { protected: vec!["DiagTrack".into()], ..h };
        assert_eq!(set(&c, &r, &h, item, true), ["DiagTrack"]);
        assert!(is_protected(item, &r), "the rest is done all the same");
    }
}
