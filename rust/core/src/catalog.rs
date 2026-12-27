//! Programs offered on the Install tab: popular, free, and downloaded by winget from their makers' own sites.

use serde::Serialize;

use crate::Text;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Browsers,
    Chat,
    Media,
    Office,
    Tools,
    Security,
    Games,
    Development,
    Runtimes,
}

/// In the order they are shown.
pub const CATEGORIES: [(Category, Text); 9] = [
    (Category::Browsers, Text::new("Браузеры", "Browsers")),
    (Category::Chat, Text::new("Общение", "Messaging")),
    (Category::Media, Text::new("Видео и музыка", "Video and music")),
    (Category::Office, Text::new("Документы и заметки", "Documents and notes")),
    (Category::Tools, Text::new("Утилиты", "Utilities")),
    (Category::Security, Text::new("Пароли и защита", "Passwords and security")),
    (Category::Games, Text::new("Игры", "Games")),
    (Category::Development, Text::new("Разработка", "Development")),
    (Category::Runtimes, Text::new("Компоненты для программ и игр", "Components for programs and games")),
];

pub struct Offer {
    /// Its id in the winget catalogue.
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub about: Text,
}

impl Offer {
    const fn new(id: &'static str, name: &'static str, category: Category, about: Text) -> Self {
        Self { id, name, category, about }
    }
}

pub const PROGRAMS: [Offer; 45] = [
    Offer::new(
        "Google.Chrome",
        "Google Chrome",
        Category::Browsers,
        Text::new("Быстрый браузер Google", "Google's fast browser"),
    ),
    Offer::new(
        "Mozilla.Firefox",
        "Firefox",
        Category::Browsers,
        Text::new("Браузер, который бережёт приватность", "A privacy-minded browser"),
    ),
    Offer::new(
        "Yandex.Browser",
        "Яндекс Браузер",
        Category::Browsers,
        Text::new("Браузер Яндекса", "Yandex's browser"),
    ),
    Offer::new(
        "Brave.Brave",
        "Brave",
        Category::Browsers,
        Text::new("Сам блокирует рекламу и трекеры", "Blocks ads and trackers by itself"),
    ),
    Offer::new(
        "Opera.Opera",
        "Opera",
        Category::Browsers,
        Text::new("Браузер с панелью мессенджеров", "A browser with a messenger sidebar"),
    ),
    Offer::new("Telegram.TelegramDesktop", "Telegram", Category::Chat, Text::new("Мессенджер", "Messenger")),
    Offer::new(
        "Discord.Discord",
        "Discord",
        Category::Chat,
        Text::new("Голосовые и текстовые чаты", "Voice and text chat"),
    ),
    Offer::new("Zoom.Zoom", "Zoom", Category::Chat, Text::new("Видеозвонки и конференции", "Video calls and meetings")),
    Offer::new("Rakuten.Viber", "Viber", Category::Chat, Text::new("Звонки и сообщения", "Calls and messages")),
    Offer::new(
        "VideoLAN.VLC",
        "VLC",
        Category::Media,
        Text::new("Играет любое видео и аудио", "Plays any video or audio"),
    ),
    Offer::new(
        "Daum.PotPlayer",
        "PotPlayer",
        Category::Media,
        Text::new("Лёгкий видеоплеер с тонкой настройкой", "A light, finely tunable video player"),
    ),
    Offer::new("AIMP.AIMP", "AIMP", Category::Media, Text::new("Музыкальный плеер", "Music player")),
    Offer::new(
        "OBSProject.OBSStudio",
        "OBS Studio",
        Category::Media,
        Text::new("Запись экрана и трансляции", "Screen recording and streaming"),
    ),
    Offer::new(
        "Audacity.Audacity",
        "Audacity",
        Category::Media,
        Text::new("Запись и обработка звука", "Record and edit audio"),
    ),
    Offer::new(
        "HandBrake.HandBrake",
        "HandBrake",
        Category::Media,
        Text::new("Сжатие и перекодирование видео", "Compress and convert video"),
    ),
    Offer::new(
        "TheDocumentFoundation.LibreOffice",
        "LibreOffice",
        Category::Office,
        Text::new("Документы, таблицы, презентации", "Documents, spreadsheets, slides"),
    ),
    Offer::new(
        "ONLYOFFICE.DesktopEditors",
        "ONLYOFFICE",
        Category::Office,
        Text::new("Офис, совместимый с Word и Excel", "Office compatible with Word and Excel"),
    ),
    Offer::new(
        "SumatraPDF.SumatraPDF",
        "SumatraPDF",
        Category::Office,
        Text::new("Быстрый просмотр PDF и книг", "Fast PDF and e-book viewer"),
    ),
    Offer::new(
        "Adobe.Acrobat.Reader.64-bit",
        "Acrobat Reader",
        Category::Office,
        Text::new("Просмотр и подпись PDF", "View and sign PDFs"),
    ),
    Offer::new(
        "Notepad++.Notepad++",
        "Notepad++",
        Category::Office,
        Text::new("Редактор текста и кода", "Text and code editor"),
    ),
    Offer::new(
        "Obsidian.Obsidian",
        "Obsidian",
        Category::Office,
        Text::new("Заметки и база знаний", "Notes and a knowledge base"),
    ),
    Offer::new("7zip.7zip", "7-Zip", Category::Tools, Text::new("Архиватор: zip, 7z, rar", "Archiver: zip, 7z, rar")),
    Offer::new("RARLab.WinRAR", "WinRAR", Category::Tools, Text::new("Архиватор RAR и ZIP", "RAR and ZIP archiver")),
    Offer::new(
        "voidtools.Everything",
        "Everything",
        Category::Tools,
        Text::new("Мгновенный поиск файлов", "Instant file search"),
    ),
    Offer::new(
        "ShareX.ShareX",
        "ShareX",
        Category::Tools,
        Text::new("Скриншоты и запись экрана", "Screenshots and screen recording"),
    ),
    Offer::new(
        "Microsoft.PowerToys",
        "PowerToys",
        Category::Tools,
        Text::new("Полезные утилиты от Microsoft", "Handy tools from Microsoft"),
    ),
    Offer::new(
        "qBittorrent.qBittorrent",
        "qBittorrent",
        Category::Tools,
        Text::new("Торрент-клиент без рекламы", "Ad-free torrent client"),
    ),
    Offer::new(
        "Rufus.Rufus",
        "Rufus",
        Category::Tools,
        Text::new("Загрузочная флешка с Windows", "Bootable USB drives"),
    ),
    Offer::new(
        "CrystalDewWorld.CrystalDiskInfo",
        "CrystalDiskInfo",
        Category::Tools,
        Text::new("Здоровье дисков", "Drive health"),
    ),
    Offer::new(
        "CPUID.CPU-Z",
        "CPU-Z",
        Category::Tools,
        Text::new("Всё о процессоре и памяти", "CPU and memory details"),
    ),
    Offer::new(
        "AnyDesk.AnyDesk",
        "AnyDesk",
        Category::Tools,
        Text::new("Удалённый доступ к компьютеру", "Remote access to a PC"),
    ),
    Offer::new(
        "KeePassXCTeam.KeePassXC",
        "KeePassXC",
        Category::Security,
        Text::new("Пароли в зашифрованном файле", "Passwords in an encrypted file"),
    ),
    Offer::new(
        "Bitwarden.Bitwarden",
        "Bitwarden",
        Category::Security,
        Text::new("Менеджер паролей с синхронизацией", "Password manager with sync"),
    ),
    Offer::new(
        "Malwarebytes.Malwarebytes",
        "Malwarebytes",
        Category::Security,
        Text::new("Поиск вредоносных программ", "Malware scanner"),
    ),
    Offer::new(
        "Valve.Steam",
        "Steam",
        Category::Games,
        Text::new("Магазин и библиотека игр", "Game store and library"),
    ),
    Offer::new(
        "EpicGames.EpicGamesLauncher",
        "Epic Games",
        Category::Games,
        Text::new("Игры Epic и бесплатные раздачи", "Epic games and free giveaways"),
    ),
    Offer::new("GOG.Galaxy", "GOG Galaxy", Category::Games, Text::new("Игры без DRM", "DRM-free games")),
    Offer::new(
        "Microsoft.VisualStudioCode",
        "VS Code",
        Category::Development,
        Text::new("Редактор кода", "Code editor"),
    ),
    Offer::new("Git.Git", "Git", Category::Development, Text::new("Контроль версий", "Version control")),
    Offer::new(
        "Python.Python.3.14",
        "Python 3.14",
        Category::Development,
        Text::new("Язык программирования", "Programming language"),
    ),
    Offer::new(
        "OpenJS.NodeJS.LTS",
        "Node.js LTS",
        Category::Development,
        Text::new("JavaScript вне браузера", "JavaScript outside the browser"),
    ),
    Offer::new(
        "Microsoft.VCRedist.2015+.x64",
        "Visual C++ 2015-2022",
        Category::Runtimes,
        Text::new("Нужен многим программам и играм", "Needed by many programs and games"),
    ),
    Offer::new(
        "Microsoft.DotNet.DesktopRuntime.8",
        ".NET Desktop Runtime 8",
        Category::Runtimes,
        Text::new("Нужен программам на .NET", "Needed by .NET programs"),
    ),
    Offer::new(
        "Microsoft.DirectX",
        "DirectX",
        Category::Runtimes,
        Text::new("Старые части DirectX для игр", "Legacy DirectX parts for games"),
    ),
    Offer::new(
        "Oracle.JavaRuntimeEnvironment",
        "Java",
        Category::Runtimes,
        Text::new("Для программ на Java", "For Java programs"),
    ),
];

/// A ready-made set of programs.
pub struct Preset {
    pub id: &'static str,
    pub name: Text,
    pub programs: &'static [&'static str],
}

pub const PRESETS: [Preset; 3] = [
    Preset {
        id: "basics",
        name: Text::new("После переустановки Windows", "Fresh Windows"),
        programs: &[
            "Google.Chrome",
            "7zip.7zip",
            "VideoLAN.VLC",
            "Telegram.TelegramDesktop",
            "SumatraPDF.SumatraPDF",
            "Microsoft.VCRedist.2015+.x64",
            "Microsoft.DotNet.DesktopRuntime.8",
        ],
    },
    Preset {
        id: "games",
        name: Text::new("Для игр", "Gaming"),
        programs: &[
            "Valve.Steam",
            "EpicGames.EpicGamesLauncher",
            "Discord.Discord",
            "Microsoft.VCRedist.2015+.x64",
            "Microsoft.DirectX",
        ],
    },
    Preset {
        id: "work",
        name: Text::new("Для работы", "Work"),
        programs: &[
            "ONLYOFFICE.DesktopEditors",
            "Zoom.Zoom",
            "Telegram.TelegramDesktop",
            "Notepad++.Notepad++",
            "ShareX.ShareX",
            "voidtools.Everything",
        ],
    },
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_catalogue_is_whole() {
        let ids: HashSet<&str> = PROGRAMS.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), PROGRAMS.len(), "no program twice");
        for (category, _) in CATEGORIES {
            assert!(PROGRAMS.iter().any(|p| p.category == category), "{category:?} is empty");
        }
        for preset in &PRESETS {
            assert!(preset.programs.iter().all(|p| ids.contains(p)), "{} offers what is not there", preset.id);
        }
    }
}
