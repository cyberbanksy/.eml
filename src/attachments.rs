//! Write the email's non-inline attachments to a directory the caller chose.
//!
//! Attachment file names are attacker-controlled. Only the final path component
//! is kept, control characters and path separators are removed, and Windows
//! device names are prefixed so they cannot address a device. Files are created
//! with `O_EXCL` (and `O_NOFOLLOW` on Unix) as mode 0600, so an existing file or
//! a planted symlink is left untouched. Two attachments in one email that
//! sanitize to the same name get `-2`, `-3`, …. A file already in the directory
//! is an error, the same policy as `verify --extract`, unless it already holds
//! exactly the attachment's bytes, so converting the same email again works.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};
use crate::fsutil::{create_private_dir, write_exclusive};
use crate::parser::{Attachment, ParsedEmail};

const MAX_NAME_BYTES: usize = 200;

/// Names Windows rejects even with an extension (`CON.txt` is `CON`).
fn is_reserved_device(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (upper.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.as_bytes()[3].is_ascii_digit()
        && upper.as_bytes()[3] != b'0')
}

fn stripped(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{2028}' | '\u{2029}'
        )
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}')
}

/// A single safe path component, or `attachment` when nothing usable remains.
pub(crate) fn sanitize_attachment_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut name: String = base.chars().filter(|c| !stripped(*c)).collect();
    name = name.trim().to_string();
    while name.ends_with([' ', '.']) {
        name.pop();
    }
    if name.is_empty() || name == "." || name == ".." {
        name = "attachment".to_string();
    }
    // Windows looks at the text before the first dot, ignoring the extension.
    let device = name.split('.').next().unwrap_or(name.as_str());
    if is_reserved_device(device) {
        name.insert(0, '_');
    }
    limit_len(&name)
}

fn limit_len(name: &str) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name.to_string();
    }
    let (stem, ext) = split_ext(name);
    let ext = if ext.len() < MAX_NAME_BYTES { ext } else { "" };
    let mut end = MAX_NAME_BYTES - ext.len();
    let stem_bytes = stem.len().min(end);
    end = stem_bytes;
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &stem[..end])
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

fn dedupe(name: &str, used: &HashSet<String>) -> Result<String> {
    if !used.contains(name) {
        return Ok(name.to_string());
    }
    let (stem, ext) = split_ext(name);
    for n in 2..10_000 {
        let candidate = format!("{stem}-{n}{ext}");
        if !used.contains(&candidate) {
            return Ok(candidate);
        }
    }
    Err(Error::Io(std::io::Error::other(format!(
        "too many attachments named {name}"
    ))))
}

/// `dir.join(name)` with a guarantee the result is that directory plus one component.
fn joined(dir: &Path, name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || name.contains(['/', '\\'])
        || name == "."
        || name == ".."
        || Path::new(name)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(Error::Io(std::io::Error::other(format!(
            "refusing attachment name {name:?}"
        ))));
    }
    Ok(dir.join(name))
}

fn stays_inside(dir: &Path, file: &Path) -> Result<()> {
    if crate::fsutil::path_stays_in_dir(dir, file) {
        return Ok(());
    }
    let _ = std::fs::remove_file(file);
    Err(Error::Io(std::io::Error::other(format!(
        "refusing to write outside {}: {}",
        dir.display(),
        file.display()
    ))))
}

/// True when `path` is a regular file (not a symlink) that already holds `data`.
fn already_written(path: &Path, data: &[u8]) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_file() && meta.len() == data.len() as u64)
        && std::fs::read(path).is_ok_and(|existing| existing == data)
}

/// Write [`ParsedEmail::listed_attachments`] into `dir`, creating it as mode 0700
/// when it does not already exist. Inline `cid:` images are not written: they
/// are part of the rendered page. Returns the files written, in header order.
pub(crate) fn extract_attachments(eml: &ParsedEmail, dir: &Path) -> Result<Vec<PathBuf>> {
    let listed: Vec<&Attachment> = eml.listed_attachments();
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    create_private_dir(dir)?;
    let mut used = HashSet::new();
    let mut written = Vec::new();
    for attachment in listed {
        let name = dedupe(&sanitize_attachment_name(&attachment.filename), &used)?;
        used.insert(name.clone());
        let path = joined(dir, &name)?;
        // A second run over the same email finds its own files. Nothing is
        // replaced: a file with different bytes is still an error.
        if !already_written(&path, &attachment.data) {
            write_exclusive(&path, &attachment.data)?;
        }
        stays_inside(dir, &path)?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ParsedEmail;

    fn attachment(
        filename: &str,
        content_type: &str,
        data: &[u8],
        cid: Option<&str>,
    ) -> Attachment {
        Attachment {
            filename: filename.to_string(),
            content_type: content_type.to_string(),
            data: data.to_vec(),
            content_id: cid.map(str::to_string),
            display_size: None,
        }
    }

    fn email(attachments: Vec<Attachment>) -> ParsedEmail {
        ParsedEmail {
            attachments,
            ..Default::default()
        }
    }

    #[test]
    fn sanitizes_hostile_names() {
        let cases = [
            ("report.pdf", "report.pdf"),
            ("../../etc/passwd", "passwd"),
            ("/etc/passwd", "passwd"),
            (r"..\..\windows\system32\cmd.exe", "cmd.exe"),
            ("foo/bar", "bar"),
            (r"foo\bar", "bar"),
            ("..", "attachment"),
            (".", "attachment"),
            ("", "attachment"),
            ("???", "attachment"),
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("COM1.dat", "_COM1.dat"),
            ("LPT9", "_LPT9"),
            ("COM0", "COM0"),
            ("file.CON", "file.CON"),
            ("a\u{0000}b.txt", "ab.txt"),
            ("a\n/b.txt", "b.txt"),
            ("foo:bar?.pdf", "foobar.pdf"),
            ("a\u{202E}b.txt", "ab.txt"),
            (" trailing . ", "trailing"),
            (".hidden", ".hidden"),
            ("NUL.txt", "_NUL.txt"),
            ("aux.", "_aux"),
            ("PRN ", "_PRN"),
            (r"..\..\ ", "attachment"),
        ];
        for (raw, expect) in cases {
            assert_eq!(sanitize_attachment_name(raw), expect, "{raw:?}");
        }
        let long = format!("{}.pdf", "a".repeat(250));
        let capped = sanitize_attachment_name(&long);
        assert!(capped.len() <= MAX_NAME_BYTES, "{}", capped.len());
        assert!(capped.ends_with(".pdf"));
        assert!(!capped.contains('/') && !capped.contains('\\'));
    }

    #[test]
    fn writes_listed_files_and_skips_inline_images() {
        let dir = tempfile::tempdir().unwrap();
        let mut eml = email(vec![
            attachment("logo.png", "image/png", b"PNG", Some("logo")),
            attachment("../../etc/passwd", "text/plain", b"secret-bytes", None),
            attachment("CON.txt", "text/plain", b"device", None),
            // Has a Content-ID, but the body does not show it: a real attachment.
            attachment("photo.jpg", "image/jpeg", b"JPG", Some("f_abc")),
        ]);
        eml.html_body = r#"<img src="cid:logo">"#.into();
        let written = extract_attachments(&eml, dir.path()).unwrap();
        let names: Vec<_> = written
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["passwd", "_CON.txt", "photo.jpg"]);
        assert_eq!(std::fs::read(&written[0]).unwrap(), b"secret-bytes");
        assert_eq!(std::fs::read(&written[1]).unwrap(), b"device");
        assert!(!dir.path().join("etc").exists());
        assert!(!dir.path().parent().unwrap().join("passwd").exists());
        let root = std::fs::canonicalize(dir.path()).unwrap();
        for path in &written {
            assert_eq!(
                std::fs::canonicalize(path).unwrap().parent(),
                Some(root.as_path())
            );
        }
    }

    #[test]
    fn dedupes_within_the_message_only() {
        let dir = tempfile::tempdir().unwrap();
        let eml = email(vec![
            attachment("report.pdf", "application/pdf", b"one", None),
            attachment("subdir/report.pdf", "application/pdf", b"two", None),
        ]);
        let written = extract_attachments(&eml, dir.path()).unwrap();
        assert_eq!(std::fs::read(&written[0]).unwrap(), b"one");
        assert_eq!(
            written[1].file_name().unwrap().to_string_lossy(),
            "report-2.pdf"
        );
        assert_eq!(std::fs::read(&written[1]).unwrap(), b"two");
    }

    #[test]
    fn refuses_to_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("report.pdf");
        std::fs::write(&existing, b"keep").unwrap();
        let eml = email(vec![attachment(
            "report.pdf",
            "application/pdf",
            b"new",
            None,
        )]);
        let err = extract_attachments(&eml, dir.path()).unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite"), "{err}");
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    }

    #[test]
    fn a_second_run_over_the_same_email_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let eml = email(vec![
            attachment("report.pdf", "application/pdf", b"same", None),
            attachment("notes.txt", "text/plain", b"text", None),
        ]);
        let first = extract_attachments(&eml, dir.path()).unwrap();
        let second = extract_attachments(&eml, dir.path()).unwrap();
        assert_eq!(first, second);
        assert_eq!(std::fs::read(&second[0]).unwrap(), b"same");

        // Same name, different bytes: still refused, and the file is kept.
        let changed = email(vec![attachment(
            "report.pdf",
            "application/pdf",
            b"other",
            None,
        )]);
        let err = extract_attachments(&changed, dir.path()).unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite"), "{err}");
        assert_eq!(std::fs::read(&first[0]).unwrap(), b"same");
    }

    #[test]
    fn empty_list_does_not_create_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("atts");
        let written = extract_attachments(&ParsedEmail::default(), &dest).unwrap();
        assert!(written.is_empty());
        assert!(!dest.exists());
    }

    #[cfg(unix)]
    #[test]
    fn files_are_owner_only_and_the_new_dir_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("atts");
        let eml = email(vec![attachment("note.txt", "text/plain", b"x", None)]);
        let written = extract_attachments(&eml, &dest).unwrap();
        let file_mode = std::fs::metadata(&written[0]).unwrap().permissions().mode() & 0o777;
        let dir_mode = std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(dir_mode, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_file_and_symlink_directory() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        let dest = dir.path().join("atts");
        std::fs::create_dir(&dest).unwrap();
        std::os::unix::fs::symlink(&outside, dest.join("note.txt")).unwrap();
        let eml = email(vec![attachment("note.txt", "text/plain", b"new", None)]);
        let err = extract_attachments(&eml, &dest).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");

        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = extract_attachments(&eml, &link).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(std::fs::read_dir(&real).unwrap().next().is_none());
    }
}
