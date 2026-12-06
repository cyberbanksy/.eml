use std::path::Path;

use doteml::integrations::*;

#[test]
fn macos_quick_action_plists() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/Users/me/my bin/doteml");
    let workflow = install_macos_at(home.path(), exe).unwrap();
    let info = plist::Value::from_file(workflow.join("Contents/Info.plist")).unwrap();
    let doc = plist::Value::from_file(workflow.join("Contents/document.wflow")).unwrap();

    let service = &info.as_dictionary().unwrap()["NSServices"]
        .as_array()
        .unwrap()[0];
    let service = service.as_dictionary().unwrap();
    let menu = service["NSMenuItem"].as_dictionary().unwrap()["default"]
        .as_string()
        .unwrap();
    assert_eq!(menu, "Convert EML to PDF");
    let types: Vec<_> = service["NSSendFileTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_string().unwrap())
        .collect();
    assert!(types.contains(&"public.email-message"));
    assert!(types.contains(&"com.microsoft.outlook.msg"));

    let action = &doc.as_dictionary().unwrap()["actions"].as_array().unwrap()[0];
    let script = action.as_dictionary().unwrap()["action"]
        .as_dictionary()
        .unwrap()["ActionParameters"]
        .as_dictionary()
        .unwrap()["COMMAND_STRING"]
        .as_string()
        .unwrap();
    assert!(
        script.contains("'/Users/me/my bin/doteml' \"${files[@]}\""),
        "{script}"
    );
    assert!(!script.contains("--remote-images"), "{script}");
    assert!(script.contains("*.msg"), "{script}");

    uninstall_macos_at(home.path()).unwrap();
    assert!(!workflow.exists());
}

/// The old batch file ran file names through cmd.exe. Uninstall and upgrade
/// must both get rid of it, on any OS that can hold the files.
#[test]
fn windows_sendto_legacy_batch_file_is_detected_and_removed() {
    let appdata = tempfile::tempdir().unwrap();
    let sendto = appdata.path().join("Microsoft/Windows/SendTo");
    std::fs::create_dir_all(&sendto).unwrap();
    let bat = sendto.join("Convert EML to PDF.bat");
    let lnk = sendto.join("Convert EML to PDF.lnk");

    assert!(!windows_sendto_outdated_at(appdata.path()));
    std::fs::write(&bat, "@echo off\r\n\"doteml.exe\" %*\r\n").unwrap();
    std::fs::write(&lnk, b"shortcut").unwrap();
    assert!(windows_sendto_outdated_at(appdata.path()));

    uninstall_windows_sendto_at(appdata.path()).unwrap();
    assert!(!bat.exists() && !lnk.exists());
    assert_eq!(
        upgrade_windows_sendto_at(appdata.path(), Path::new("doteml.exe")).unwrap(),
        SendToUpgrade::NotNeeded
    );
}

/// Without PowerShell the shortcut cannot be written. The batch file still goes.
#[cfg(not(windows))]
#[test]
fn windows_sendto_upgrade_removes_the_batch_file_even_if_the_shortcut_fails() {
    let appdata = tempfile::tempdir().unwrap();
    let sendto = appdata.path().join("Microsoft/Windows/SendTo");
    std::fs::create_dir_all(&sendto).unwrap();
    let bat = sendto.join("Convert EML to PDF.bat");
    std::fs::write(&bat, "@echo off\r\n\"doteml.exe\" %*\r\n").unwrap();
    assert_eq!(
        upgrade_windows_sendto_at(appdata.path(), Path::new("doteml.exe")).unwrap(),
        SendToUpgrade::Removed
    );
    assert!(!bat.exists());
}

/// What a shortcut points at, read back through the same Windows API Explorer uses.
#[cfg(windows)]
fn shortcut_field(shortcut: &Path, field: &str) -> String {
    let script = format!(
        "(New-Object -ComObject WScript.Shell).CreateShortcut($env:DOTEML_SHORTCUT).{field}"
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("DOTEML_SHORTCUT", shortcut)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[cfg(windows)]
#[test]
fn windows_sendto_is_a_shortcut_to_the_program_not_a_batch_file() {
    let appdata = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let sendto = appdata.path().join("Microsoft/Windows/SendTo");
    std::fs::create_dir_all(&sendto).unwrap();
    let bat = sendto.join("Convert EML to PDF.bat");
    std::fs::write(&bat, "@echo off\r\n\"doteml.exe\" %*\r\n").unwrap();

    assert_eq!(
        upgrade_windows_sendto_at(appdata.path(), &exe).unwrap(),
        SendToUpgrade::Replaced
    );
    assert!(!bat.exists(), "the batch file must be gone");
    let shortcut = sendto.join("Convert EML to PDF.lnk");
    assert!(shortcut.is_file());
    let target = shortcut_field(&shortcut, "TargetPath");
    assert_eq!(
        std::fs::canonicalize(&target).unwrap(),
        std::fs::canonicalize(&exe).unwrap(),
        "{target}"
    );
    assert_eq!(shortcut_field(&shortcut, "Arguments"), SENDTO_ARGS);

    // Installing again over an existing shortcut works.
    assert_eq!(
        install_windows_sendto_at(appdata.path(), &exe).unwrap(),
        shortcut
    );
    uninstall_windows_sendto_at(appdata.path()).unwrap();
    assert!(!shortcut.exists());
}

#[test]
fn linux_desktop_entry_quotes_exec() {
    let data = tempfile::tempdir().unwrap();
    let desktop = install_linux_at(data.path(), Path::new("/opt/my env/bin/doteml")).unwrap();
    let content = std::fs::read_to_string(&desktop).unwrap();
    assert!(
        content.contains(r#"Exec="/opt/my env/bin/doteml" %F"#),
        "{content}"
    );
    assert!(content.contains("MimeType=message/rfc822;application/vnd.ms-outlook;"));
    uninstall_linux_at(data.path()).unwrap();
    assert!(!desktop.exists());
}

#[test]
fn macos_auto_install_runs_once() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/homebrew/bin/doteml");

    let first = auto_install_macos_at(home.path(), exe).unwrap();
    assert!(first.is_some(), "first run installs the Quick Action");
    assert!(macos_installed_at(home.path()));

    assert!(auto_install_macos_at(home.path(), exe).unwrap().is_none());
}

#[test]
fn macos_auto_install_respects_uninstall() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/homebrew/bin/doteml");
    install_macos_at(home.path(), exe).unwrap();
    uninstall_macos_at(home.path()).unwrap();

    assert!(auto_install_macos_at(home.path(), exe).unwrap().is_none());
    assert!(
        !macos_installed_at(home.path()),
        "a removed Quick Action stays removed"
    );
}

#[test]
fn macos_auto_install_refreshes_existing_action() {
    let home = tempfile::tempdir().unwrap();
    let old = install_macos_at(home.path(), Path::new("/old/doteml")).unwrap();
    std::fs::remove_file(old.join("Contents/Info.plist")).unwrap();

    let exe = Path::new("/opt/homebrew/bin/doteml");
    assert!(auto_install_macos_at(home.path(), exe).unwrap().is_none());
    let doc = std::fs::read_to_string(old.join("Contents/document.wflow")).unwrap();
    assert!(
        doc.contains("/opt/homebrew/bin/doteml"),
        "rewritten for this binary"
    );
    assert!(old.join("Contents/Info.plist").exists());
}

#[test]
fn macos_auto_install_adds_msg_to_an_older_action() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/homebrew/bin/doteml");
    let workflow = auto_install_macos_at(home.path(), exe).unwrap().unwrap();
    let doc_path = workflow.join("Contents/document.wflow");
    let old = std::fs::read_to_string(&doc_path)
        .unwrap()
        .replace("*.msg", "*.ignored");
    std::fs::write(&doc_path, old).unwrap();

    assert!(auto_install_macos_at(home.path(), exe).unwrap().is_none());
    let script = macos_installed_script(home.path()).unwrap();
    assert!(script.contains("*.msg"), "{script}");
}

#[test]
fn macos_auto_install_drops_the_remote_images_flag() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/homebrew/bin/doteml");
    let workflow = auto_install_macos_at(home.path(), exe).unwrap().unwrap();

    // An older action passed --remote-images, which loads tracking pixels.
    let doc_path = workflow.join("Contents/document.wflow");
    let old = std::fs::read_to_string(&doc_path).unwrap();
    let old = old.replacen("files[@]", "--remote-images files[@]", 1);
    std::fs::write(&doc_path, old).unwrap();
    assert!(
        macos_installed_script(home.path())
            .unwrap()
            .contains("--remote-images")
    );

    assert!(auto_install_macos_at(home.path(), exe).unwrap().is_none());
    let script = macos_installed_script(home.path()).unwrap();
    assert!(!script.contains("--remote-images"), "{script}");
    assert!(script.contains("*.msg"), "{script}");
}

#[test]
fn macos_auto_install_leaves_a_removed_action_removed_even_when_old() {
    let home = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/homebrew/bin/doteml");
    install_macos_at(home.path(), exe).unwrap();
    uninstall_macos_at(home.path()).unwrap();
    auto_install_macos_at(home.path(), exe).unwrap();
    assert!(!macos_installed_at(home.path()));
}

/// A throwaway preferences domain, deleted when dropped so a failing test leaves
/// nothing behind. The real `pbs` domain is never touched.
#[cfg(target_os = "macos")]
struct TestDomain(String);

#[cfg(target_os = "macos")]
impl TestDomain {
    fn new() -> Self {
        // The clock only ticks in microseconds here, so parallel tests need the
        // counter to get distinct domains.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(format!(
            "com.doteml.test.{}.{nanos}.{n}",
            std::process::id()
        ))
    }

    fn defaults(&self, args: &[&str]) -> std::process::Output {
        std::process::Command::new("defaults")
            .arg(args[0])
            .arg(&self.0)
            .args(&args[1..])
            .output()
            .unwrap()
    }

    /// The domain as the system sees it, through `defaults export`.
    fn export(&self) -> plist::Dictionary {
        let out = self.defaults(&["export", "-"]);
        assert!(out.status.success(), "{out:?}");
        plist::Value::from_reader_xml(out.stdout.as_slice())
            .unwrap()
            .into_dictionary()
            .unwrap()
    }

    fn status(&self) -> plist::Dictionary {
        self.export()["NSServicesStatus"]
            .as_dictionary()
            .unwrap()
            .clone()
    }
}

#[cfg(target_os = "macos")]
impl Drop for TestDomain {
    fn drop(&mut self) {
        self.defaults(&["delete"]);
        // `defaults delete` empties the domain but leaves its plist behind.
        if let Some(home) = dirs::home_dir() {
            let _ = std::fs::remove_file(
                home.join("Library/Preferences")
                    .join(format!("{}.plist", self.0)),
            );
        }
    }
}

#[cfg(target_os = "macos")]
fn seed_status(domain: &TestDomain, key: &str, context_menu: bool) {
    let out = domain.defaults(&[
        "write",
        "NSServicesStatus",
        &format!(
            "<dict><key>{key}</key><dict><key>presentation_modes</key><dict>\
             <key>ContextMenu</key><{context_menu}/></dict></dict></dict>"
        ),
    ]);
    assert!(out.status.success(), "{out:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn quick_action_status_enable_writes_booleans() {
    use doteml::services_prefs::*;
    let domain = TestDomain::new();
    assert_eq!(quick_action_enabled(&domain.0), None);

    enable_quick_action(&domain.0, false).unwrap();
    assert_eq!(quick_action_enabled(&domain.0), Some(true));

    // pbs ignores the strings "1"/"0", so these must be real booleans.
    let modes = domain.status()[&quick_action_key()]
        .as_dictionary()
        .unwrap()["presentation_modes"]
        .as_dictionary()
        .unwrap()
        .clone();
    for (mode, on) in [
        ("ContextMenu", true),
        ("FinderPreview", true),
        ("ServicesMenu", true),
        ("TouchBar", false),
    ] {
        assert_eq!(modes[mode], plist::Value::Boolean(on), "{mode}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn quick_action_status_respects_an_existing_off_entry_unless_forced() {
    use doteml::services_prefs::*;
    let domain = TestDomain::new();
    seed_status(&domain, &quick_action_key(), false);
    assert_eq!(quick_action_enabled(&domain.0), Some(false));

    enable_quick_action(&domain.0, false).unwrap();
    assert_eq!(
        quick_action_enabled(&domain.0),
        Some(false),
        "user's choice kept"
    );

    enable_quick_action(&domain.0, true).unwrap();
    assert_eq!(quick_action_enabled(&domain.0), Some(true));
}

#[cfg(target_os = "macos")]
#[test]
fn quick_action_status_repairs_an_entry_written_as_strings() {
    use doteml::services_prefs::*;
    let domain = TestDomain::new();
    let key = quick_action_key();
    // What `defaults write` leaves without -bool: pbs ignores these strings, so
    // Finder hides the action while the entry looks switched on.
    let out = domain.defaults(&[
        "write",
        "NSServicesStatus",
        &format!(
            "<dict><key>{key}</key><dict>\
             <key>enabled_context_menu</key><string>1</string>\
             <key>presentation_modes</key><dict>\
             <key>ContextMenu</key><string>1</string>\
             <key>ServicesMenu</key><string>1</string>\
             </dict></dict></dict>"
        ),
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        quick_action_enabled(&domain.0),
        None,
        "a string flag is no record of a choice"
    );

    enable_quick_action(&domain.0, false).unwrap();
    assert_eq!(quick_action_enabled(&domain.0), Some(true));
    let entry = domain.status()[&key].as_dictionary().unwrap().clone();
    let modes = entry["presentation_modes"].as_dictionary().unwrap();
    assert_eq!(modes["ContextMenu"], plist::Value::Boolean(true));
    assert_eq!(
        entry["enabled_context_menu"].as_string(),
        Some("1"),
        "other keys in the entry are kept"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn quick_action_status_leaves_other_entries_alone() {
    use doteml::services_prefs::*;
    let domain = TestDomain::new();
    let other = "(null) - Other Action - runWorkflowAsService";
    seed_status(&domain, other, true);
    let out = domain.defaults(&["write", "Unrelated", "-bool", "true"]);
    assert!(out.status.success(), "{out:?}");

    enable_quick_action(&domain.0, true).unwrap();
    let status = domain.status();
    assert!(status.contains_key(other));
    assert!(status.contains_key(&quick_action_key()));
    assert_eq!(domain.export()["Unrelated"], plist::Value::Boolean(true));

    remove_quick_action_status(&domain.0).unwrap();
    assert_eq!(quick_action_enabled(&domain.0), None);
    let status = domain.status();
    assert!(status.contains_key(other), "only our entry is removed");
    assert!(!status.contains_key(&quick_action_key()));
    assert_eq!(domain.export()["Unrelated"], plist::Value::Boolean(true));
}

#[cfg(target_os = "macos")]
#[test]
fn quick_action_status_force_keeps_a_keyboard_shortcut() {
    use doteml::services_prefs::*;
    let domain = TestDomain::new();
    let key = quick_action_key();
    let out = domain.defaults(&[
        "write",
        "NSServicesStatus",
        &format!(
            "<dict><key>{key}</key><dict><key>key_equivalent</key><string>@^e</string>\
             <key>presentation_modes</key><dict><key>ContextMenu</key><false/></dict></dict></dict>"
        ),
    ]);
    assert!(out.status.success(), "{out:?}");

    enable_quick_action(&domain.0, true).unwrap();
    assert_eq!(quick_action_enabled(&domain.0), Some(true));
    let entry = domain.status()[&key].as_dictionary().unwrap().clone();
    assert_eq!(entry["key_equivalent"].as_string(), Some("@^e"));
}

#[test]
fn macos_workflow_is_a_finder_quick_action() {
    let home = tempfile::tempdir().unwrap();
    let workflow = install_macos_at(home.path(), Path::new("/opt/homebrew/bin/doteml")).unwrap();
    let info = plist::Value::from_file(workflow.join("Contents/Info.plist")).unwrap();
    let doc = plist::Value::from_file(workflow.join("Contents/document.wflow")).unwrap();

    // An icon is what puts it under Quick Actions instead of the bare context menu.
    let service = info.as_dictionary().unwrap()["NSServices"]
        .as_array()
        .unwrap()[0]
        .as_dictionary()
        .unwrap()
        .clone();
    assert!(service.contains_key("NSIconName"));

    // Without the input types macOS says "There was a problem with the input to the Service".
    let meta = doc.as_dictionary().unwrap()["workflowMetaData"]
        .as_dictionary()
        .unwrap();
    for key in ["serviceInputTypeIdentifier", "inputTypeIdentifier"] {
        assert_eq!(
            meta[key].as_string(),
            Some("com.apple.Automator.fileSystemObject"),
            "{key}"
        );
    }
    assert_eq!(
        meta["serviceApplicationBundleID"].as_string(),
        Some("com.apple.finder")
    );
    assert!(meta.contains_key("presentationMode"));

    // The current Run Shell Script action, so Automator doesn't warn about an old version.
    let action = doc.as_dictionary().unwrap()["actions"].as_array().unwrap()[0]
        .as_dictionary()
        .unwrap()["action"]
        .as_dictionary()
        .unwrap();
    assert_eq!(
        action["BundleIdentifier"].as_string(),
        Some("com.apple.RunShellScript")
    );
    assert_eq!(action["AMActionVersion"].as_string(), Some("2.0.3"));
}
