//! winget's exit codes turned into a short reason shown next to the program.

use serde::Serialize;

use super::End;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Installed; a restart of Windows finishes it.
    Reboot,
    /// The newest version is already there.
    UpToDate,
    /// Installed; the program shows its new version after it is closed and opened.
    RestartApp,
    /// It was installed before.
    Already,

    /// The installer finished, but the version did not change.
    NoChange,
    /// The program was open, so its installer could not replace it.
    Running,

    NotFound,
    /// The download does not come from the maker as far as Sweep can prove, see `source.rs`. Nothing was downloaded.
    Unproven,
    /// The downloaded file is not the one in the catalogue.
    Hash,
    Download,
    /// The connection broke.
    Net,
    /// The vendor's server answered with an error.
    Server,
    /// The installer is not at its address any more.
    Gone,
    /// No connection to the internet.
    Network,
    InUse,
    /// Another installation is running.
    Busy,
    Deps,
    Disk,
    Memory,
    /// Windows must be restarted before this can be installed.
    RebootFirst,
    Cancel,
    Policy,
    /// The installer refuses administrator rights, and running it as the user did not work either.
    NoAdmin,
    /// winget's catalogue is broken and could not be repaired.
    Source,
    Timeout,
    /// winget could not be started.
    NoWinget,
    /// Something else: the code is shown.
    Code,
}

impl Reason {
    /// The program is up to date after all.
    pub fn is_success(self) -> bool {
        matches!(self, Self::Reboot | Self::UpToDate | Self::RestartApp | Self::Already)
    }

    /// Usually works a few seconds later.
    pub fn worth_a_retry(self) -> bool {
        matches!(self, Self::Net | Self::Server | Self::Download)
    }
}

pub const NOT_FOUND: u32 = 0x8A15_0014;
pub const NOT_APPLICABLE: u32 = 0x8A15_002B;
pub const PROHIBITS_ELEVATION: u32 = 0x8A15_0056;

/// `None` for a plain success.
pub fn of(end: End) -> Option<Reason> {
    use Reason::*;
    let code = match end {
        End::Exit(0) => return None,
        End::TimedOut => return Some(Timeout),
        End::NotStarted => return Some(NoWinget),
        End::Exit(code) => code,
    };
    Some(match code {
        // AppInstallerErrors.h
        NOT_APPLICABLE | 0x8A15_010D | 0x8A15_010E => UpToDate,
        NOT_FOUND => NotFound,
        0x8A15_0011 => Hash,
        0x8A15_0008 | 0x8A15_002E => Download,
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => InUse,
        0x8A15_0102 => Busy,
        0x8A15_0104 | 0x8A15_0110 => Deps,
        0x8A15_0105 => Disk,
        0x8A15_0106 => Memory,
        0x8A15_0107 => Network,
        0x8A15_0109 | 0x8A15_010B => Reboot,
        0x8A15_010A => RebootFirst,
        0x8A15_010C => Cancel,
        0x8A15_010F => Policy,
        PROHIBITS_ELEVATION => NoAdmin,
        0x8A15_000A | 0x8A15_000B | 0x8A15_000F => Source,
        // Passed on from the HTTP code of Windows: the connection itself (0x80072xxx), Delivery Optimization that made
        // no progress (0x80D02xxx), or an HTTP error of the server (0x8019xxxx, so 0x801901F8 is 504)
        0x8007_2000..=0x8007_2FFF | 0x80D0_2002 | 0x80D0_200B | 0x80D0_2011 | 0x80D0_2017 => Net,
        0x8019_0194 | 0x8019_019A => Gone,
        0x8019_0000..=0x8019_FFFF => Server,
        _ => Code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        for (code, reason) in [
            (0x8A15_002B, Reason::UpToDate),
            (0x8A15_0011, Reason::Hash),
            (0x8A15_0101, Reason::InUse),
            (0x801901F8, Reason::Server),
            (0x80190194, Reason::Gone),
            (0x80072EFE, Reason::Net),
            (0x8A15_0008, Reason::Download),
            (0x8A15_000F, Reason::Source),
            (0x80070005, Reason::Code),
        ] {
            assert_eq!(of(End::Exit(code)), Some(reason), "{code:#x}");
        }
        assert_eq!(of(End::Exit(0)), None);
        assert_eq!(of(End::TimedOut), Some(Reason::Timeout));
        assert!(Reason::UpToDate.is_success() && !Reason::NoChange.is_success());
        assert!(Reason::Net.worth_a_retry() && !Reason::Gone.worth_a_retry());
        assert_eq!(serde_json::to_string(&Reason::RebootFirst).unwrap(), "\"rebootfirst\"");
    }
}
