//! Right-click integrations: macOS Quick Action, Windows Send To, Linux Open With.

use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use plist::{Dictionary, Value};

use crate::error::{Error, Result};
#[cfg(target_os = "macos")]
use crate::services_prefs;

pub const ACTION_NAME: &str = "Convert EML to PDF";

const FINDER_ID: &str = "com.apple.finder";
const FINDER_PATH: &str = "/System/Library/CoreServices/Finder.app";
const FILES_INPUT: &str = "com.apple.Automator.fileSystemObject";
/// Quick Action icon (Automator's "Documents" image).
const ICON: &str = "NSTouchBarDocuments";

/// Path the right-click action should run. Prefers the `doteml` on PATH when it is
/// this same binary, so a Homebrew `bin/doteml` symlink is recorded instead of a
/// versioned Cellar path that disappears on upgrade.
pub fn exe_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(stable_exe_path(&exe, |name| which::which(name).ok()))
}

pub(crate) fn stable_exe_path(exe: &Path, lookup: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let same = |a: &Path, b: &Path| match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if let Some(name) = exe.file_name().and_then(|n| n.to_str())
        && let Some(on_path) = lookup(name)
        && same(&on_path, exe)
    {
        return on_path;
    }
    let parts: Vec<_> = exe.components().collect();
    if let Some(i) = parts.iter().position(|c| c.as_os_str() == "Cellar")
        && let Some(name) = exe.file_name()
    {
        let prefix: PathBuf = parts[..i].iter().collect();
        let linked = prefix.join("bin").join(name);
        if same(&linked, exe) {
            return linked;
        }
    }
    exe.to_path_buf()
}

fn home() -> Result<PathBuf> {
    dirs::home_dir().ok_or_else(|| Error::Backend("cannot find your home directory".into()))
}

/// Quote for a POSIX shell, like Python's `shlex.quote`.
pub(crate) fn sh_quote(arg: &str) -> String {
    let safe = !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@%+=:,./_-".contains(&b));
    if safe {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r#"'"'"'"#))
    }
}

/// Desktop Entry spec: quote, escape `" ` $ \` inside quotes, and double literal `%`.
pub(crate) fn desktop_quote(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn uuid_v4() -> String {
    let a = RandomState::new().hash_one(std::time::SystemTime::now());
    let b = RandomState::new().hash_one(a);
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

// --- macOS Quick Action ---

fn macos_workflow(home: &Path) -> PathBuf {
    home.join("Library/Services")
        .join(format!("{ACTION_NAME}.workflow"))
}

fn macos_script(exe: &Path) -> String {
    let exe = sh_quote(&exe.to_string_lossy());
    format!(
        "files=()\n\
         for f in \"$@\"; do\n  \
         [[ \"${{f:l}}\" == *.eml || \"${{f:l}}\" == *.msg ]] && files+=(\"$f\")\ndone\n\
         (( ${{#files}} )) || exit 0\n\
         if out=$({exe} \"${{files[@]}}\" 2>&1); then\n  \
         osascript -e 'display notification \"Converted to PDF\" with title \"doteml\"'\n\
         else\n  \
         osascript -e 'on run argv' -e 'display alert \"doteml failed\" message (item 1 of argv)' -e 'end run' \"$out\"\n\
         fi\n"
    )
}

fn dict(pairs: Vec<(&str, Value)>) -> Value {
    Value::Dictionary(
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<Dictionary>(),
    )
}

fn strings(items: &[&str]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|s| Value::String((*s).to_string()))
            .collect(),
    )
}

pub fn install_macos() -> Result<PathBuf> {
    let workflow = install_macos_at(&home()?, &exe_path()?)?;
    // An explicit install means "show it", even if it was switched off before.
    #[cfg(target_os = "macos")]
    services_prefs::enable_quick_action(services_prefs::PBS_DOMAIN, true)?;
    refresh_macos_services();
    Ok(workflow)
}

pub fn install_macos_at(home: &Path, exe: &Path) -> Result<PathBuf> {
    let workflow = macos_workflow(home);
    let contents = workflow.join("Contents");
    if workflow.exists() {
        std::fs::remove_dir_all(&workflow)?;
    }
    std::fs::create_dir_all(&contents)?;

    let action = dict(vec![
        (
            "AMAccepts",
            dict(vec![
                ("Container", Value::String("List".into())),
                ("Optional", Value::Boolean(true)),
                ("Types", strings(&["com.apple.cocoa.string"])),
            ]),
        ),
        ("AMActionVersion", Value::String("2.0.3".into())),
        ("AMApplication", strings(&["Automator"])),
        (
            "AMBundleIdentifier",
            Value::String("com.apple.RunShellScript-Action".into()),
        ),
        ("AMCategory", strings(&["AMCategoryUtilities"])),
        (
            "AMParameterProperties",
            dict(
                [
                    "COMMAND_STRING",
                    "CheckedForUserDefaultShell",
                    "inputMethod",
                    "shell",
                    "source",
                ]
                .into_iter()
                .map(|k| (k, dict(vec![])))
                .collect(),
            ),
        ),
        (
            "AMProvides",
            dict(vec![
                ("Container", Value::String("List".into())),
                ("Types", strings(&["com.apple.cocoa.string"])),
            ]),
        ),
        (
            "ActionBundlePath",
            Value::String("/System/Library/Automator/Run Shell Script.action".into()),
        ),
        ("ActionName", Value::String("Run Shell Script".into())),
        (
            "ActionParameters",
            dict(vec![
                ("COMMAND_STRING", Value::String(macos_script(exe))),
                ("CheckedForUserDefaultShell", Value::Boolean(true)),
                ("inputMethod", Value::Integer(1.into())),
                ("shell", Value::String("/bin/zsh".into())),
                ("source", Value::String(String::new())),
            ]),
        ),
        (
            "BundleIdentifier",
            Value::String("com.apple.RunShellScript".into()),
        ),
        ("CFBundleVersion", Value::String("2.0.3".into())),
        ("CanShowSelectedItemsWhenRun", Value::Boolean(false)),
        ("CanShowWhenRun", Value::Boolean(true)),
        ("Category", strings(&["AMCategoryUtilities"])),
        ("Class Name", Value::String("RunShellScriptAction".into())),
        ("InputUUID", Value::String(uuid_v4())),
        ("Keywords", strings(&["Shell", "Script"])),
        ("OutputUUID", Value::String(uuid_v4())),
        ("UUID", Value::String(uuid_v4())),
        ("UnlocalizedApplications", strings(&["Automator"])),
        (
            "arguments",
            dict(
                [
                    ("0", "inputMethod", Value::Integer(0.into())),
                    ("1", "CheckedForUserDefaultShell", Value::Boolean(false)),
                    ("2", "source", Value::String(String::new())),
                    ("3", "COMMAND_STRING", Value::String(String::new())),
                    ("4", "shell", Value::String("/bin/sh".into())),
                ]
                .into_iter()
                .map(|(i, name, default)| {
                    (
                        i,
                        dict(vec![
                            ("default value", default),
                            ("name", Value::String(name.into())),
                            ("required", Value::String("0".into())),
                            ("type", Value::String("0".into())),
                            ("uuid", Value::String(i.into())),
                        ]),
                    )
                })
                .collect(),
            ),
        ),
        ("isViewVisible", Value::Boolean(true)),
    ]);
    let document = dict(vec![
        ("AMApplicationBuild", Value::String("523".into())),
        ("AMApplicationVersion", Value::String("2.10".into())),
        ("AMDocumentVersion", Value::String("2".into())),
        (
            "actions",
            Value::Array(vec![dict(vec![
                ("action", action),
                ("isViewVisible", Value::Boolean(true)),
            ])]),
        ),
        ("connectors", dict(vec![])),
        (
            // What Automator writes for a Finder Quick Action that receives files:
            // without the input types, macOS rejects the input ("There was a problem
            // with the input to the Service"), and without an icon and presentation
            // mode the action is listed as a bare context-menu item, not a Quick Action.
            "workflowMetaData",
            dict(vec![
                ("applicationBundleID", Value::String(FINDER_ID.into())),
                (
                    "applicationBundleIDsByPath",
                    dict(vec![(FINDER_PATH, Value::String(FINDER_ID.into()))]),
                ),
                ("applicationPath", Value::String(FINDER_PATH.into())),
                ("applicationPaths", strings(&[FINDER_PATH])),
                ("inputTypeIdentifier", Value::String(FILES_INPUT.into())),
                (
                    "outputTypeIdentifier",
                    Value::String("com.apple.Automator.nothing".into()),
                ),
                ("presentationMode", Value::Integer(15.into())),
                ("processesInput", Value::Boolean(false)),
                (
                    "serviceApplicationBundleID",
                    Value::String(FINDER_ID.into()),
                ),
                ("serviceApplicationPath", Value::String(FINDER_PATH.into())),
                (
                    "serviceInputTypeIdentifier",
                    Value::String(FILES_INPUT.into()),
                ),
                (
                    "serviceOutputTypeIdentifier",
                    Value::String("com.apple.Automator.nothing".into()),
                ),
                ("serviceProcessesInput", Value::Boolean(false)),
                ("systemImageName", Value::String(ICON.into())),
                ("useAutomaticInputType", Value::Boolean(false)),
                (
                    "workflowTypeIdentifier",
                    Value::String("com.apple.Automator.servicesMenu".into()),
                ),
            ]),
        ),
    ]);
    let info = dict(vec![(
        "NSServices",
        Value::Array(vec![dict(vec![
            ("NSBackgroundColorName", Value::String("background".into())),
            ("NSIconName", Value::String(ICON.into())),
            (
                "NSMenuItem",
                dict(vec![("default", Value::String(ACTION_NAME.into()))]),
            ),
            ("NSMessage", Value::String("runWorkflowAsService".into())),
            (
                "NSRequiredContext",
                dict(vec![(
                    "NSApplicationIdentifier",
                    Value::String(FINDER_ID.into()),
                )]),
            ),
            // public.email-message covers Mail's and Outlook's .eml types.
            // com.microsoft.outlook.msg is the type Outlook registers for .msg;
            // without Outlook installed, Finder may not offer the action for .msg
            // and `doteml file.msg` still works.
            (
                "NSSendFileTypes",
                strings(&[
                    "public.email-message",
                    "com.apple.mail.email",
                    "com.microsoft.outlook.msg",
                ]),
            ),
        ])]),
    )]);

    let to_io = |e: plist::Error| Error::Io(std::io::Error::other(e));
    document
        .to_file_xml(contents.join("document.wflow"))
        .map_err(to_io)?;
    info.to_file_xml(contents.join("Info.plist"))
        .map_err(to_io)?;
    Ok(workflow)
}

pub fn uninstall_macos() -> Result<()> {
    uninstall_macos_at(&home()?)?;
    // Best-effort: the action is already gone, and a stale entry hides nothing.
    #[cfg(target_os = "macos")]
    let _ = services_prefs::remove_quick_action_status(services_prefs::PBS_DOMAIN);
    Ok(())
}

pub fn uninstall_macos_at(home: &Path) -> Result<()> {
    let workflow = macos_workflow(home);
    if workflow.exists() {
        std::fs::remove_dir_all(workflow)?;
    }
    // Removed on purpose: don't add it back on the next run.
    mark_auto_setup_done(home)?;
    refresh_macos_services();
    Ok(())
}

/// Whether the Quick Action is installed.
pub fn macos_installed_at(home: &Path) -> bool {
    macos_workflow(home).exists()
}

/// The shell script an installed Quick Action runs, if it can be read.
pub fn macos_installed_script(home: &Path) -> Option<String> {
    let doc = plist::Value::from_file(macos_workflow(home).join("Contents/document.wflow")).ok()?;
    let action = doc.as_dictionary()?.get("actions")?.as_array()?.first()?;
    let params = action
        .as_dictionary()?
        .get("action")?
        .as_dictionary()?
        .get("ActionParameters")?
        .as_dictionary()?;
    Some(params.get("COMMAND_STRING")?.as_string()?.to_string())
}

/// An installed Quick Action from an older doteml: it does not accept `.msg`,
/// or it passes `--remote-images` and so loads tracking pixels.
fn macos_action_outdated(home: &Path) -> bool {
    macos_installed_script(home)
        .is_some_and(|s| s.contains("--remote-images") || !s.contains("*.msg"))
}

/// Whether Finder is set to show the Quick Action in its right-click menu;
/// `None` when macOS has no record of it yet.
pub fn macos_quick_action_enabled() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        services_prefs::quick_action_enabled(services_prefs::PBS_DOMAIN)
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// Written once doteml has set up the Quick Action by itself (or the user removed
/// it), so the automatic setup in [`auto_install_macos_at`] happens only once.
fn auto_setup_marker(home: &Path) -> PathBuf {
    home.join("Library/Application Support/doteml/quick-action-setup")
}

fn mark_auto_setup_done(home: &Path) -> Result<()> {
    let marker = auto_setup_marker(home);
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(marker, b"")?;
    Ok(())
}

/// Installs the Quick Action the first time doteml runs, since package managers
/// (Homebrew, the install script) cannot write to `~/Library` themselves.
/// An existing action is rewritten in the current format. Returns the workflow path
/// if it was newly installed. Runs at most once per user:
/// after `doteml uninstall` it stays removed, and `doteml install` adds it back.
pub fn auto_install_macos_at(home: &Path, exe: &Path) -> Result<Option<PathBuf>> {
    if auto_setup_marker(home).exists() {
        // Bring an action from an older doteml up to date, where the user keeps it.
        if macos_action_outdated(home) {
            install_macos_at(home, exe)?;
        }
        return Ok(None);
    }
    let installed = if macos_installed_at(home) {
        // Rewrite an action left by an older doteml (0.2.0 wrote one that Finder
        // rejected), keeping it where the user has it.
        install_macos_at(home, exe)?;
        None
    } else {
        Some(install_macos_at(home, exe)?)
    };
    mark_auto_setup_done(home)?;
    Ok(installed)
}

/// [`auto_install_macos_at`] for the current user, unless `DOTEML_NO_AUTO_INSTALL`
/// or `CI` is set. Does nothing in debug builds, so `cargo run` and `cargo test`
/// never install a Quick Action that points at `target/debug`.
pub fn auto_install_macos() -> Result<Option<PathBuf>> {
    if cfg!(debug_assertions)
        || std::env::var_os("DOTEML_NO_AUTO_INSTALL").is_some()
        || std::env::var_os("CI").is_some()
    {
        return Ok(None);
    }
    let home = home()?;
    let first_run = !auto_setup_marker(&home).exists();
    let outdated = macos_action_outdated(&home);
    let installed = auto_install_macos_at(&home, &exe_path()?)?;
    let rewrote = (first_run || outdated) && macos_installed_at(&home);
    let shown = macos_installed_at(&home) && show_quick_action_if_unset();
    if rewrote || shown {
        refresh_macos_services();
    }
    Ok(installed)
}

/// Writes the "shown in Finder" entry when macOS has none, which also covers
/// actions installed by 0.2.1/0.2.2. Absent-only: a user who switched it off keeps
/// it off. Returns whether anything was written.
fn show_quick_action_if_unset() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_quick_action_enabled().is_none()
            && services_prefs::enable_quick_action(services_prefs::PBS_DOMAIN, false).is_ok()
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// Asks macOS to re-scan `~/Library/Services` so Finder lists the change right away.
pub fn refresh_macos_services() {
    // The AppKit call is the supported way and needs no running NSApplication;
    // `pbs -update` stays as a fallback since neither reports failure.
    #[cfg(target_os = "macos")]
    objc2_app_kit::NSUpdateDynamicServices();
    let pbs = Path::new("/System/Library/CoreServices/pbs");
    if cfg!(target_os = "macos") && pbs.exists() {
        let _ = std::process::Command::new(pbs)
            .arg("-update")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

// --- Windows Send To ---

fn sendto_dir(appdata: &Path) -> PathBuf {
    appdata.join("Microsoft").join("Windows").join("SendTo")
}

/// The Send To entry: a shortcut straight to `doteml.exe`. Explorer starts the
/// program itself and hands it each selected path as one argument.
fn sendto_shortcut(appdata: &Path) -> PathBuf {
    sendto_dir(appdata).join(format!("{ACTION_NAME}.lnk"))
}

/// The entry doteml 0.2.6 and older installed. Explorer runs a batch file
/// through `cmd.exe` and quotes a path only when it has a space, so `&`, `^`
/// and `%NAME%` in a file name were read as commands: sending
/// `Invoice&calc&.eml` ran `calc`. It is removed wherever it is found.
fn sendto_legacy_bat(appdata: &Path) -> PathBuf {
    sendto_dir(appdata).join(format!("{ACTION_NAME}.bat"))
}

/// Keeps the console window open after a right-click conversion, as the old
/// batch file's `pause` did.
pub const SENDTO_ARGS: &str = "--pause";

/// Writes the shortcut. The paths travel in the environment, not in the
/// script text, so nothing in them is parsed as PowerShell.
const SHORTCUT_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
    $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:DOTEML_SHORTCUT); \
    $s.TargetPath = $env:DOTEML_TARGET; \
    $s.Arguments = $env:DOTEML_ARGUMENTS; \
    $s.Description = $env:DOTEML_DESCRIPTION; \
    $s.Save()";

fn appdata() -> Result<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join("AppData").join("Roaming")))
        .ok_or_else(|| Error::Backend("cannot find %APPDATA%".into()))
}

pub fn install_windows_sendto() -> Result<PathBuf> {
    install_windows_sendto_at(&appdata()?, &exe_path()?)
}

pub fn install_windows_sendto_at(appdata: &Path, exe: &Path) -> Result<PathBuf> {
    let shortcut = sendto_shortcut(appdata);
    std::fs::create_dir_all(sendto_dir(appdata))?;
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SHORTCUT_SCRIPT])
        .env("DOTEML_SHORTCUT", &shortcut)
        .env("DOTEML_TARGET", exe)
        .env("DOTEML_ARGUMENTS", SENDTO_ARGS)
        .env("DOTEML_DESCRIPTION", ACTION_NAME)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            Error::Backend(format!(
                "cannot run PowerShell to add the Send To entry: {e}"
            ))
        })?;
    if !output.status.success() || !shortcut.exists() {
        return Err(Error::Backend(format!(
            "could not create the Send To shortcut: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    remove_legacy_sendto_at(appdata)?;
    Ok(shortcut)
}

/// Whether the batch file from 0.2.6 or older is still installed.
pub fn windows_sendto_outdated_at(appdata: &Path) -> bool {
    sendto_legacy_bat(appdata).exists()
}

fn remove_legacy_sendto_at(appdata: &Path) -> Result<()> {
    let bat = sendto_legacy_bat(appdata);
    if bat.exists() {
        std::fs::remove_file(bat)?;
    }
    Ok(())
}

/// What [`upgrade_windows_sendto`] did with an old batch-file entry.
#[derive(Debug, PartialEq, Eq)]
pub enum SendToUpgrade {
    /// No old entry was installed.
    NotNeeded,
    /// The batch file was replaced by the shortcut.
    Replaced,
    /// The shortcut could not be written, so the batch file was only removed.
    Removed,
}

/// Replace the batch file an older doteml installed. If the shortcut cannot be
/// written the batch file still goes: a missing entry is safer than one that
/// runs commands from a file name.
pub fn upgrade_windows_sendto_at(appdata: &Path, exe: &Path) -> Result<SendToUpgrade> {
    if !windows_sendto_outdated_at(appdata) {
        return Ok(SendToUpgrade::NotNeeded);
    }
    if install_windows_sendto_at(appdata, exe).is_ok() {
        return Ok(SendToUpgrade::Replaced);
    }
    remove_legacy_sendto_at(appdata)?;
    Ok(SendToUpgrade::Removed)
}

/// [`upgrade_windows_sendto_at`] for the current user. Like the macOS setup, it
/// does nothing in debug builds or when `DOTEML_NO_AUTO_INSTALL` or `CI` is set.
pub fn upgrade_windows_sendto() -> Result<SendToUpgrade> {
    if cfg!(debug_assertions)
        || std::env::var_os("DOTEML_NO_AUTO_INSTALL").is_some()
        || std::env::var_os("CI").is_some()
    {
        return Ok(SendToUpgrade::NotNeeded);
    }
    upgrade_windows_sendto_at(&appdata()?, &exe_path()?)
}

pub fn uninstall_windows_sendto() -> Result<()> {
    uninstall_windows_sendto_at(&appdata()?)
}

pub fn uninstall_windows_sendto_at(appdata: &Path) -> Result<()> {
    let shortcut = sendto_shortcut(appdata);
    if shortcut.exists() {
        std::fs::remove_file(shortcut)?;
    }
    remove_legacy_sendto_at(appdata)
}

// --- Linux "Open With" desktop entry ---

fn data_home() -> Result<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/share")))
        .ok_or_else(|| Error::Backend("cannot find your data directory".into()))
}

fn desktop_file(data_home: &Path) -> PathBuf {
    data_home.join("applications/doteml.desktop")
}

pub fn install_linux() -> Result<PathBuf> {
    let data_home = data_home()?;
    let desktop = install_linux_at(&data_home, &exe_path()?)?;
    if let Ok(updater) = which::which("update-desktop-database") {
        let _ = std::process::Command::new(updater)
            .arg(data_home.join("applications"))
            .output();
    }
    Ok(desktop)
}

pub fn install_linux_at(data_home: &Path, exe: &Path) -> Result<PathBuf> {
    let desktop = desktop_file(data_home);
    if let Some(parent) = desktop.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        &desktop,
        format!(
            "[Desktop Entry]\nType=Application\nName={ACTION_NAME}\n\
             Comment=Convert .eml and Outlook .msg files to PDF\nExec={} %F\n\
             MimeType=message/rfc822;application/vnd.ms-outlook;\nNoDisplay=true\nTerminal=false\n",
            desktop_quote(&exe.to_string_lossy())
        ),
    )?;
    Ok(desktop)
}

pub fn uninstall_linux() -> Result<()> {
    uninstall_linux_at(&data_home()?)
}

pub fn uninstall_linux_at(data_home: &Path) -> Result<()> {
    let desktop = desktop_file(data_home);
    if desktop.exists() {
        std::fs::remove_file(desktop)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_quote_escapes_specials() {
        assert_eq!(desktop_quote(r#"a"b$c%d"#), r#""a\"b\$c%%d""#);
    }

    #[test]
    fn sh_quote_matches_shlex() {
        assert_eq!(sh_quote("/usr/local/bin/doteml"), "/usr/local/bin/doteml");
        assert_eq!(
            sh_quote("/Users/me/my bin/doteml"),
            "'/Users/me/my bin/doteml'"
        );
        assert_eq!(sh_quote("it's"), r#"'it'"'"'s'"#);
    }

    #[test]
    fn stable_path_prefers_symlink_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let cellar = dir.path().join("Cellar/doteml/0.2.0/bin");
        std::fs::create_dir_all(&cellar).unwrap();
        let real = cellar.join("doteml");
        std::fs::write(&real, "").unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        // Symlink resolution is the mechanism; Homebrew only exists on Unix.
        #[cfg(unix)]
        {
            let link = dir.path().join("bin/doteml");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            // On PATH and the same file: use the PATH entry.
            assert_eq!(stable_exe_path(&real, |_| Some(link.clone())), link);
            // Not on PATH but under Cellar: rewrite to <prefix>/bin.
            assert_eq!(stable_exe_path(&real, |_| None), link);
        }
        // Unrelated binary on PATH: keep the real path.
        let other = dir.path().join("other");
        std::fs::write(&other, "").unwrap();
        let plain = dir.path().join("plain-doteml");
        std::fs::write(&plain, "").unwrap();
        assert_eq!(stable_exe_path(&plain, |_| Some(other.clone())), plain);
    }

    #[test]
    fn uuids_are_unique_v4() {
        let (a, b) = (uuid_v4(), uuid_v4());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
    }
}
