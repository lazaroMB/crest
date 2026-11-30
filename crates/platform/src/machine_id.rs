//! The identifier the operating system gives this machine, which the key
//! of crest's secrets file is derived from ([`crate::secrets`]): the file
//! copied to another machine, or restored from a backup on one, does not
//! open there.
//!
//! - macOS: the `IOPlatformUUID` of the hardware, from `ioreg`.
//! - Linux and other Unix: `/etc/machine-id`, else the D-Bus one.
//! - Windows: `MachineGuid` of the registry, from `reg`.
//!
//! It is read once per process. It is not a secret (any program of the
//! machine can read it): it ties the file to the machine, no more.

use std::sync::OnceLock;

/// The machine's identifier; `None` where the system has none (a
/// container without `/etc/machine-id`).
///
/// # Errors
///
/// When the system has one but it could not be read now (the program
/// that prints it did not start). Not remembered: the next call asks
/// again.
pub fn machine_id() -> Result<Option<String>, String> {
    static ID: OnceLock<Option<String>> = OnceLock::new();
    if let Some(id) = ID.get() {
        return Ok(id.clone());
    }
    let id = read()?;
    Ok(ID.get_or_init(|| id).clone())
}

#[cfg(target_os = "macos")]
fn read() -> Result<Option<String>, String> {
    // By its full path: crest.app starts with a minimal `PATH`.
    let output = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .map_err(|err| format!("ioreg did not run: {err}"))?;
    if !output.status.success() {
        return Err(format!("ioreg failed ({})", output.status));
    }
    Ok(platform_uuid(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read() -> Result<Option<String>, String> {
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        match std::fs::read_to_string(path) {
            Ok(text) if !text.trim().is_empty() => return Ok(Some(text.trim().to_owned())),
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("cannot read {path}: {err}")),
        }
    }
    Ok(None)
}

#[cfg(windows)]
fn read() -> Result<Option<String>, String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let reg = std::path::PathBuf::from(root)
        .join("System32")
        .join("reg.exe");
    let mut command = std::process::Command::new(reg);
    command.args([
        "query",
        "HKLM\\SOFTWARE\\Microsoft\\Cryptography",
        "/v",
        "MachineGuid",
    ]);
    crate::process::background(&mut command);
    let output = command
        .output()
        .map_err(|err| format!("reg did not run: {err}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(machine_guid(&String::from_utf8_lossy(&output.stdout)))
}

/// The value of `IOPlatformUUID` in what `ioreg` prints:
/// `"IOPlatformUUID" = "0A1B…"`.
#[cfg(any(target_os = "macos", test))]
fn platform_uuid(ioreg: &str) -> Option<String> {
    let line = ioreg.lines().find(|line| line.contains("IOPlatformUUID"))?;
    let value = line.split_once('=')?.1.trim().trim_matches('"');
    (!value.is_empty()).then(|| value.to_owned())
}

/// The value of `MachineGuid` in what `reg query` prints:
/// `MachineGuid    REG_SZ    0a1b…`.
#[cfg(any(windows, test))]
fn machine_guid(reg: &str) -> Option<String> {
    let line = reg.lines().find(|line| line.contains("MachineGuid"))?;
    let value = line.split_whitespace().last()?;
    (value != "MachineGuid" && value != "REG_SZ").then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uuid_is_found_in_what_ioreg_prints() {
        let ioreg = "+-o J314sAP  <class IOPlatformExpertDevice>\n    {\n      \
                     \"IOPlatformSerialNumber\" = \"X\"\n      \
                     \"IOPlatformUUID\" = \"0A1B2C3D-0000-1111-2222-333344445555\"\n    }\n";
        assert_eq!(
            platform_uuid(ioreg).as_deref(),
            Some("0A1B2C3D-0000-1111-2222-333344445555")
        );
        assert_eq!(platform_uuid("nothing here"), None);
        assert_eq!(platform_uuid("\"IOPlatformUUID\" = \"\""), None);
    }

    #[test]
    fn the_guid_is_found_in_what_reg_prints() {
        let reg = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Cryptography\r\n    \
                   MachineGuid    REG_SZ    0a1b2c3d-0000-1111-2222-333344445555\r\n\r\n";
        assert_eq!(
            machine_guid(reg).as_deref(),
            Some("0a1b2c3d-0000-1111-2222-333344445555")
        );
        assert_eq!(machine_guid("ERROR: not found"), None);
        assert_eq!(machine_guid("    MachineGuid    REG_SZ"), None);
    }

    #[test]
    fn this_machine_answers_the_same_twice() {
        let first = machine_id();
        assert_eq!(first, machine_id());
    }
}
