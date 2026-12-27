//! A Windows restore point before big changes, at most one a day.

use std::io;
use std::time::Duration;

use crate::registry::{Registry, Value};
use crate::settings::{self, Settings};
use crate::{Ctx, sys};

pub fn is_due(settings: &Settings) -> bool {
    settings.restore_point && settings::is_older(&settings.last_restore_point, 24)
}

/// Make one if it is due. Without one the work goes on: Sweep's own copies do not depend on it.
pub fn before(ctx: &Ctx, settings: &mut Settings, reg: &impl Registry, what: &str) {
    if !is_due(settings) {
        return;
    }
    match create(reg, &format!("Sweep: {what}")) {
        Ok(()) => {
            // That took a while: what the user has changed in the settings meanwhile stays
            *settings = settings::load(ctx);
            settings.last_restore_point = settings::now();
            settings::save(ctx, settings);
        }
        Err(e) => ctx.log(&format!("restore point: {e}")),
    }
}

/// Fails when System Protection is off for the system drive.
pub fn create(reg: &impl Registry, name: &str) -> io::Result<()> {
    // Windows allows one point in 24 hours; the limit is lifted for this one
    let (key, limit) =
        (r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore", "SystemRestorePointCreationFrequency");
    let before = reg.value(key, limit);
    reg.set(key, limit, &Value::Number(0))?;
    let name: String = name.chars().filter(|c| !matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\n' | '\r')).collect();
    let script = format!(
        "try {{ Checkpoint-Computer -Description '{name}' -RestorePointType MODIFY_SETTINGS -EA Stop -WA SilentlyContinue; 'ok' }} \
         catch {{ $_.Exception.Message }}"
    );
    let said = sys::powershell(&script, Duration::from_secs(300));
    match before {
        Some(value) => reg.set(key, limit, &value)?,
        None => reg.delete_value(key, limit)?,
    }
    let said = said?;
    if said.ends_with("ok") { Ok(()) } else { Err(io::Error::other(said)) }
}
