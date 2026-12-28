//! Windows autostart via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use std::path::Path;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Mila";

#[cfg(windows)]
fn set_value(name: &str, enabled: bool, exe: &Path) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if enabled {
        let cmd = format!("\"{}\"", exe.to_string_lossy());
        key.set_value(name, &cmd).map_err(|e| e.to_string())
    } else {
        match key.delete_value(name) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(windows)]
fn value_exists(name: &str) -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>(name).ok())
        .is_some()
}

/// Adds or removes the `Mila` value in `HKCU\...\Run` pointing at the current executable.
pub fn apply(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        set_value(VALUE_NAME, enabled, &exe)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
    }
}

/// True when the `Mila` autostart value currently exists in the registry.
pub fn active() -> bool {
    #[cfg(windows)]
    {
        value_exists(VALUE_NAME)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn registry_roundtrip_with_test_value() {
        let name = "MilaUnitTestValue";
        let exe = Path::new(r"C:\Program Files\Mila\mila.exe");

        set_value(name, true, exe).expect("set value");
        assert!(value_exists(name));
        {
            use winreg::RegKey;
            use winreg::enums::HKEY_CURRENT_USER;
            let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN_KEY).unwrap();
            let cmd: String = key.get_value(name).unwrap();
            assert_eq!(cmd, "\"C:\\Program Files\\Mila\\mila.exe\"");
        }

        set_value(name, false, exe).expect("delete value");
        assert!(!value_exists(name));
        // deleting a missing value is not an error
        set_value(name, false, exe).expect("delete missing value");
    }
}
