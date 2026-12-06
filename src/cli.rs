//! Command-line interface for `doteml` and the `eml2*` shortcuts.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::convert::{ConvertOptions, Format, convert};
use crate::fsutil::{create_dir_all_nofollow, write_exclusive};
use crate::page::{Orientation, PageSize, PdfPage};
use crate::remote::RemoteMode;
use crate::render::{BackendChoice, RenderOptions, Renderer};
use crate::{browser, integrations, verify};

#[derive(Args, Debug, Clone)]
pub struct CommonOpts {
    /// .eml or .msg files, or a directory of them
    // Not `required`: `--extract-attachments message.eml` is parsed with an empty
    // list, and run_convert puts that path back. An empty list is still an error.
    #[arg(required = false)]
    pub files: Vec<PathBuf>,
    /// Output file, or a directory when converting a directory of .eml or .msg files
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// JPG quality
    #[arg(short, long, default_value_t = 85, value_parser = clap::value_parser!(u8).range(1..=100))]
    pub quality: u8,
    /// Which remote images to load. With no value, load every image, including pixels
    #[arg(
        long,
        value_enum,
        num_args = 0..=1,
        default_missing_value = "all",
        overrides_with_all = ["no_remote_images", "allow_trackers"]
    )]
    pub remote_images: Option<RemoteMode>,
    /// Load every remote image, including tracking pixels
    #[arg(long, overrides_with_all = ["remote_images", "no_remote_images"])]
    pub allow_trackers: bool,
    /// Do not load web images or styles, so the output contacts nothing
    #[arg(long, overrides_with_all = ["remote_images", "allow_trackers"])]
    pub no_remote_images: bool,
    /// Rendering engine
    #[arg(long, value_enum, default_value_t = BackendChoice::Auto, env = "DOTEML_BACKEND")]
    pub backend: BackendChoice,
    /// PDF paper size. WebKit ignores this and writes one tall page
    #[arg(long, value_enum, default_value_t = PageSize::Letter)]
    pub page_size: PageSize,
    /// PDF paper orientation. WebKit ignores this and writes one tall page
    #[arg(long, value_enum, default_value_t = Orientation::Portrait)]
    pub orientation: Orientation,
    /// Write non-inline attachments to DIR, or beside the output when DIR is omitted
    ///
    /// The flag alone (and `--extract-attachments -`) uses `<output-name>_attachments`
    /// next to each output file. A directory literally named `-` is `./-`.
    #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = "-")]
    pub extract_attachments: Option<PathBuf>,
    /// Also convert .eml and .msg files in subdirectories
    #[arg(long)]
    pub recursive: bool,
    /// Wait for Enter before exiting (the Windows Send To entry uses this so
    /// its console window stays open)
    #[arg(long, hide = true)]
    pub pause: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "doteml",
    version,
    about = "Convert .eml and Outlook .msg files to PDF, PNG, JPG, or HTML.",
    after_help = "Examples:\n  \
        doteml message.eml\n  \
        doteml file.msg\n  \
        doteml -f png *.eml\n  \
        doteml --page-size a4 --orientation landscape message.eml\n  \
        doteml --extract-attachments message.eml\n  \
        doteml inbox -o out --recursive\n  \
        doteml --allow-trackers message.eml\n  \
        doteml verify message.pdf"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Convert .eml or .msg files (default command)
    Convert {
        #[command(flatten)]
        common: CommonOpts,
        /// Output format
        #[arg(short, long, value_enum, default_value_t = Format::Pdf)]
        format: Format,
    },
    /// Check that a rendering engine is available
    Doctor {
        #[arg(long, value_enum, default_value_t = BackendChoice::Auto, env = "DOTEML_BACKEND")]
        backend: BackendChoice,
        /// macOS: install the Finder Quick Action, or show it again if it is hidden
        #[arg(long)]
        fix: bool,
    },
    /// Check that a PDF still matches the original .eml or .msg embedded in it
    Verify {
        /// PDFs made by doteml
        #[arg(required = true)]
        pdfs: Vec<PathBuf>,
        /// Also write the embedded .eml or .msg to this file or directory
        #[arg(long)]
        extract: Option<PathBuf>,
        /// Print a JSON report
        #[arg(long)]
        json: bool,
    },
    /// Render a raw HTML file through the same pipeline (development aid)
    #[command(hide = true)]
    RenderHtml {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long, value_enum, default_value_t = Format::Png)]
        format: Format,
        #[arg(long, value_enum, default_value_t = BackendChoice::Auto, env = "DOTEML_BACKEND")]
        backend: BackendChoice,
    },
    /// Add a right-click "Convert EML to PDF" action to your OS
    Install,
    /// Remove the right-click action
    Uninstall,
}

const SUBCOMMANDS: [&str; 7] = [
    "convert",
    "doctor",
    "verify",
    "render-html",
    "install",
    "uninstall",
    "help",
];

/// Route `doteml [OPTIONS] FILES` to `convert`, like the default subcommand of the Python CLI.
pub fn route_default(mut args: Vec<OsString>) -> Vec<OsString> {
    if let Some(first) = args.get(1).and_then(|a| a.to_str()) {
        let passthrough =
            SUBCOMMANDS.contains(&first) || matches!(first, "--help" | "-h" | "--version" | "-V");
        if !passthrough {
            args.insert(1, "convert".into());
        }
    }
    args
}

pub fn main_entry() -> ExitCode {
    let cli = Cli::parse_from(route_default(std::env::args_os().collect()));
    run(cli)
}

#[derive(Parser, Debug)]
#[command(version)]
struct FormatCli {
    #[command(flatten)]
    common: CommonOpts,
}

pub fn format_entry(format: Format) -> ExitCode {
    let (name, about) = match format {
        Format::Pdf => ("eml2pdf", "Convert .eml or .msg files to PDF."),
        Format::Png => ("eml2png", "Convert .eml or .msg files to PNG."),
        Format::Jpg => ("eml2jpg", "Convert .eml or .msg files to JPG."),
        Format::Html => ("eml2html", "Convert .eml or .msg files to HTML."),
    };
    let cmd = FormatCli::command().name(name).bin_name(name).about(about);
    let matches = cmd.get_matches();
    let cli = FormatCli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    auto_setup();
    run_convert(format, cli.common)
}

/// First run on macOS: add the Finder Quick Action without a separate step.
fn auto_setup() {
    if cfg!(target_os = "macos")
        && let Ok(Some(_)) = integrations::auto_install_macos()
    {
        eprintln!(
            "doteml: added the Finder Quick Action: right-click an .eml or .msg file -> Quick Actions -> {} \
             (remove it with `doteml uninstall`)",
            integrations::ACTION_NAME
        );
    }
    if cfg!(windows) {
        match integrations::upgrade_windows_sendto() {
            Ok(integrations::SendToUpgrade::Replaced) => eprintln!(
                "doteml: replaced the Send To entry from an older version. The old one could \
                 run commands hidden in a file name."
            ),
            Ok(integrations::SendToUpgrade::Removed) => eprintln!(
                "doteml: removed the Send To entry from an older version, which could run \
                 commands hidden in a file name. Run `doteml install` to add it again."
            ),
            _ => {}
        }
    }
}

pub fn run(cli: Cli) -> ExitCode {
    if !matches!(cli.cmd, Cmd::Install | Cmd::Uninstall) {
        auto_setup();
    }
    match cli.cmd {
        Cmd::Convert { common, format } => run_convert(format, common),
        Cmd::Doctor { backend, fix } => run_doctor(backend, fix),
        Cmd::Verify {
            pdfs,
            extract,
            json,
        } => run_verify(&pdfs, extract.as_deref(), json),
        Cmd::RenderHtml {
            file,
            output,
            format,
            backend,
        } => run_render_html(&file, &output, format, backend),
        Cmd::Install => run_install(),
        Cmd::Uninstall => run_uninstall(),
    }
}

fn usage_error(msg: &str) -> ExitCode {
    eprintln!("Usage error: {msg}");
    ExitCode::from(2)
}

struct Job {
    input: PathBuf,
    output: Option<PathBuf>,
    extract_dir: Option<PathBuf>,
}

enum Inputs {
    Files(Vec<PathBuf>),
    Dirs(Vec<PathBuf>),
}

pub fn run_convert(format: Format, c: CommonOpts) -> ExitCode {
    let pause = c.pause;
    let code = convert_inputs(format, c);
    if pause {
        wait_for_enter();
    }
    code
}

fn wait_for_enter() {
    use std::io::Write;
    eprintln!();
    eprint!("Press Enter to close this window . . . ");
    let _ = std::io::stderr().flush();
    let _ = std::io::stdin().read_line(&mut String::new());
}

fn convert_inputs(format: Format, mut c: CommonOpts) -> ExitCode {
    // `--extract-attachments message.eml` must convert that file. The flag's
    // optional directory would otherwise consume the only path.
    if c.files.is_empty()
        && let Some(dir) = c.extract_attachments.clone()
        && !beside_marker(&dir)
    {
        c.files.push(dir);
        c.extract_attachments = Some(PathBuf::from("-"));
    }
    if c.files.is_empty() {
        return usage_error("an .eml or .msg file, or a directory, is required");
    }
    let inputs = match group_inputs(&c.files) {
        Ok(inputs) => inputs,
        Err(msg) => return usage_error(&msg),
    };
    let opts = ConvertOptions {
        format,
        quality: c.quality,
        remote: remote_mode(&c),
        backend: c.backend,
        page: PdfPage {
            size: c.page_size,
            orientation: c.orientation,
        },
        extract_dir: None,
    };
    match inputs {
        Inputs::Files(files) => convert_files(format, &c, opts, files),
        Inputs::Dirs(dirs) => convert_dirs(format, &c, opts, dirs),
    }
}

fn convert_files(
    format: Format,
    c: &CommonOpts,
    opts: ConvertOptions,
    files: Vec<PathBuf>,
) -> ExitCode {
    if c.recursive {
        return usage_error("--recursive applies to a directory of .eml or .msg files");
    }
    if c.output.is_some() && files.len() > 1 {
        return usage_error("--output can only be used with a single file");
    }
    let mut outputs: Vec<PathBuf> = files
        .iter()
        .map(|f| {
            c.output
                .clone()
                .unwrap_or_else(|| f.with_extension(format.extension()))
        })
        .collect();
    separate_outputs(&files, &mut outputs, format.extension());
    let nest = shared_dir_nests(c.extract_attachments.as_ref(), &outputs);
    let jobs: Vec<Job> = files
        .into_iter()
        .enumerate()
        .map(|(i, input)| Job {
            input,
            extract_dir: concrete_extract(
                c.extract_attachments.as_ref(),
                &outputs[i],
                nest.as_ref().map(|n| n[i].as_path()),
            ),
            output: Some(outputs[i].clone()),
        })
        .collect();
    run_jobs(&jobs, &opts, None, false, 0, 0)
}

fn convert_dirs(
    format: Format,
    c: &CommonOpts,
    opts: ConvertOptions,
    dirs: Vec<PathBuf>,
) -> ExitCode {
    let Some(out_root) = c.output.as_deref() else {
        return usage_error("--output is required when converting a directory");
    };
    if let Err(msg) = prepare_output_dir(out_root) {
        return usage_error(&msg);
    }
    let spec = c.extract_attachments.as_ref();
    let mut pending = Vec::new();
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let prefix = dirs.len() > 1;
    // Two input directories with the same name (`x/inbox`, `y/inbox`) get
    // `inbox-1` and `inbox-2`, so one does not overwrite the other.
    let dir_names = disambiguate(
        dirs.iter()
            .map(|dir| PathBuf::from(dir.file_name().unwrap_or_default()))
            .collect(),
    );
    for (dir, dir_name) in dirs.iter().zip(&dir_names) {
        match collect_eml(dir, c.recursive) {
            Ok(found) => {
                skipped += found.skipped_symlinks;
                for (path, err) in found.errors {
                    failed += 1;
                    eprintln!("Error: {}: {err}", path.display());
                }
                for eml in found.files {
                    let rel = eml.strip_prefix(dir).unwrap_or(eml.as_path());
                    let mut rel_out = if prefix {
                        dir_name.join(rel)
                    } else {
                        rel.to_path_buf()
                    };
                    rel_out = safe_rel(&rel_out);
                    if rel_out.as_os_str().is_empty() {
                        rel_out.push("message.eml");
                    }
                    let output = out_root.join(&rel_out).with_extension(format.extension());
                    pending.push((eml, output));
                }
            }
            Err(e) => {
                failed += 1;
                eprintln!("Error: {}: {e}", dir.display());
            }
        }
    }
    // One email writes straight into DIR. Several share DIR, so each gets a
    // subdirectory named from its path (`sub/a` for `sub/a.eml`).
    let nest = user_extract_dir(spec) && pending.len() > 1;
    let (inputs, mut outputs): (Vec<PathBuf>, Vec<PathBuf>) = pending.into_iter().unzip();
    separate_outputs(&inputs, &mut outputs, format.extension());
    let jobs: Vec<Job> = inputs
        .into_iter()
        .zip(outputs)
        .map(|(input, output)| {
            let rel = output.strip_prefix(out_root).unwrap_or(output.as_path());
            let sub = nest_name(&rel.with_extension(""));
            Job {
                input,
                extract_dir: concrete_extract(spec, &output, nest.then_some(sub.as_path())),
                output: Some(output),
            }
        })
        .collect();
    run_jobs(&jobs, &opts, Some(out_root), true, failed, skipped)
}

fn run_jobs(
    jobs: &[Job],
    base: &ConvertOptions,
    make_parents: Option<&Path>,
    summarize: bool,
    mut failed: usize,
    skipped: usize,
) -> ExitCode {
    let mut renderer = None;
    if base.format != Format::Html && !jobs.is_empty() {
        // Remote images are fetched and inlined by convert(); the browser
        // itself stays offline for every email.
        match Renderer::new(base.render_options()) {
            Ok(r) => renderer = Some(r),
            Err(e) => {
                eprintln!("Error: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let mut ok = 0usize;
    let mut left_out = 0usize;
    let mut failed_images = 0usize;
    // Output path -> the input it was written from, so one run never replaces
    // its own output and reports both as converted.
    let mut written: std::collections::HashMap<PathBuf, PathBuf> = std::collections::HashMap::new();
    for job in jobs {
        if let Some(output) = job.output.as_deref()
            && let Some(first) = written.get(output)
        {
            failed += 1;
            eprintln!(
                "Error: {}: refusing to overwrite {}, which this run wrote from {}",
                job.input.display(),
                output.display(),
                first.display()
            );
            continue;
        }
        if let (Some(root), Some(output)) = (make_parents, job.output.as_deref())
            && let Err(e) = ensure_parent_within(root, output)
        {
            failed += 1;
            eprintln!("Error: {}: {e}", job.input.display());
            continue;
        }
        let mut opts = base.clone();
        opts.extract_dir.clone_from(&job.extract_dir);
        match convert(&job.input, job.output.as_deref(), &opts, renderer.as_mut()) {
            Ok(done) => {
                ok += 1;
                failed_images += done.failed_images;
                written.insert(done.path.clone(), job.input.clone());
                println!("{} -> {}", job.input.display(), done.path.display());
                for attachment in &done.attachments {
                    println!("attachment {}", attachment.display());
                }
                if base.remote == RemoteMode::None && crate::convert::has_remote_content(&job.input)
                {
                    left_out += 1;
                }
            }
            Err(e) => {
                failed += 1; // keep going: one bad file shouldn't stop a batch
                eprintln!("Error: {}: {e}", job.input.display());
            }
        }
    }
    if left_out > 0 {
        let which = if jobs.len() == 1 {
            "This email has".to_string()
        } else {
            format!("{left_out} of these emails have")
        };
        eprintln!(
            "Note: {which} images on the web, which were left out because of --no-remote-images."
        );
    }
    if failed_images == 1 {
        eprintln!("Note: 1 web image could not be loaded and was left out.");
    } else if failed_images > 1 {
        eprintln!("Note: {failed_images} web images could not be loaded and were left out.");
    }
    if summarize {
        if jobs.is_empty() && failed == 0 {
            eprintln!("Note: no .eml or .msg files found.");
        }
        if skipped == 1 {
            eprintln!("Note: skipped 1 symlink; links are not followed.");
        } else if skipped > 1 {
            eprintln!("Note: skipped {skipped} symlinks; links are not followed.");
        }
        eprintln!("converted {ok}, failed {failed}");
    }
    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// A symlink the user named is a file (read through it, as before) unless it
/// points at a directory, which is not walked.
fn group_inputs(paths: &[PathBuf]) -> std::result::Result<Inputs, String> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for path in paths {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() && path.is_dir() => {
                return Err(format!("refusing to follow symlink: {}", path.display()));
            }
            Ok(meta) if meta.is_dir() => dirs.push(path.clone()),
            _ => files.push(path.clone()),
        }
    }
    if !dirs.is_empty() && !files.is_empty() {
        return Err("pass .eml or .msg files, or directories, not both".to_string());
    }
    if dirs.is_empty() {
        Ok(Inputs::Files(files))
    } else {
        Ok(Inputs::Dirs(dirs))
    }
}

fn prepare_output_dir(path: &Path) -> std::result::Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(format!("refusing to follow symlink: {}", path.display()))
        }
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err("--output must be a directory when converting a directory".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            create_dir_all_nofollow(path).map_err(|err| err.to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn ensure_parent_within(root: &Path, file: &Path) -> crate::Result<()> {
    let parent = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    create_dir_all_nofollow(parent)?;
    let root = std::fs::canonicalize(root)?;
    let parent = std::fs::canonicalize(parent)?;
    if parent.starts_with(&root) {
        Ok(())
    } else {
        Err(crate::Error::Io(std::io::Error::other(format!(
            "refusing to write outside {}",
            root.display()
        ))))
    }
}

struct Collected {
    files: Vec<PathBuf>,
    skipped_symlinks: usize,
    errors: Vec<(PathBuf, String)>,
}

fn collect_eml(dir: &Path, recursive: bool) -> crate::Result<Collected> {
    let mut files = Vec::new();
    let mut skipped_symlinks = 0usize;
    let mut errors = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = match std::fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(e) => {
                errors.push((current, e.to_string()));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    errors.push((current.clone(), e.to_string()));
                    continue;
                }
            };
            let path = entry.path();
            let ft = match entry.file_type() {
                Ok(ft) => ft,
                Err(e) => {
                    errors.push((path, e.to_string()));
                    continue;
                }
            };
            if ft.is_symlink() {
                let looks_like_mail =
                    eml_extension(&path) || std::fs::metadata(&path).is_ok_and(|m| m.is_dir());
                if looks_like_mail {
                    skipped_symlinks += 1;
                }
                continue;
            }
            if ft.is_dir() {
                if recursive {
                    stack.push(path);
                }
                continue;
            }
            if ft.is_file() && eml_extension(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(Collected {
        files,
        skipped_symlinks,
        errors,
    })
}

fn eml_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("eml") || e.eq_ignore_ascii_case("msg"))
}

fn remote_mode(c: &CommonOpts) -> RemoteMode {
    if c.no_remote_images {
        RemoteMode::None
    } else if c.allow_trackers {
        RemoteMode::All
    } else {
        c.remote_images.unwrap_or(RemoteMode::BlockTrackers)
    }
}

/// Drop `..` and anything else that is not a normal path component.
fn safe_rel(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        if let std::path::Component::Normal(part) = component {
            out.push(part);
        }
    }
    out
}

/// `-` is the flag's missing value: write beside the output, not into a directory named `-`.
fn beside_marker(dir: &Path) -> bool {
    dir.as_os_str() == "-"
}

fn user_extract_dir(flag: Option<&PathBuf>) -> bool {
    flag.is_some_and(|dir| !beside_marker(dir))
}

fn beside_attachments(output: &Path) -> PathBuf {
    let mut name = output.file_stem().unwrap_or_default().to_os_string();
    name.push("_attachments");
    output.with_file_name(name)
}

/// When several emails share one `--extract-attachments DIR`, each gets a
/// subdirectory so two `report.pdf` attachments cannot land on the same path.
fn shared_dir_nests(flag: Option<&PathBuf>, outputs: &[PathBuf]) -> Option<Vec<PathBuf>> {
    if !user_extract_dir(flag) || outputs.len() < 2 {
        return None;
    }
    let stems: Vec<PathBuf> = outputs
        .iter()
        .map(|o| nest_name(Path::new(o.file_stem().unwrap_or_default())))
        .collect();
    Some(disambiguate(stems))
}

/// The folder one email gets inside a shared attachment directory. Only plain
/// path components are kept. An input called `...eml` has the stem `..`, which
/// would name the directory's parent; that and an empty name become `message`.
fn nest_name(stem: &Path) -> PathBuf {
    let safe = safe_rel(stem);
    if safe.as_os_str().is_empty() {
        PathBuf::from("message")
    } else {
        safe
    }
}

/// Rename outputs that two inputs would share. `a.eml` and `a.msg` both map to
/// `a.pdf`; each then keeps its own extension instead (`a.eml.pdf`, `a.msg.pdf`).
/// An output only one input maps to is left alone.
fn separate_outputs(inputs: &[PathBuf], outputs: &mut [PathBuf], extension: &str) {
    let mut counts: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for output in outputs.iter() {
        *counts.entry(output.clone()).or_insert(0) += 1;
    }
    for (input, output) in inputs.iter().zip(outputs.iter_mut()) {
        if counts.get(output).copied().unwrap_or(0) > 1
            && let Some(name) = input.file_name()
        {
            let mut name = name.to_os_string();
            name.push(".");
            name.push(extension);
            *output = output.with_file_name(name);
        }
    }
}

fn disambiguate(keys: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut counts: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for key in &keys {
        *counts.entry(key.clone()).or_insert(0) += 1;
    }
    let mut seen: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    keys.into_iter()
        .map(|key| {
            if counts.get(&key).copied().unwrap_or(0) <= 1 {
                return key;
            }
            let n = seen.entry(key.clone()).or_insert(0);
            *n += 1;
            let mut name = key.into_os_string();
            name.push(format!("-{n}"));
            PathBuf::from(name)
        })
        .collect()
}

fn concrete_extract(flag: Option<&PathBuf>, output: &Path, nest: Option<&Path>) -> Option<PathBuf> {
    let dir = flag?;
    if beside_marker(dir) {
        return Some(beside_attachments(output));
    }
    match nest {
        Some(nest) if !nest.as_os_str().is_empty() => Some(dir.join(nest)),
        _ => Some(dir.clone()),
    }
}

fn run_render_html(file: &Path, output: &Path, format: Format, backend: BackendChoice) -> ExitCode {
    use crate::render::RenderFormat;
    let fmt = match format {
        Format::Pdf => RenderFormat::Pdf,
        Format::Png => RenderFormat::Png,
        Format::Jpg => RenderFormat::Jpg,
        Format::Html => {
            eprintln!("Error: render-html needs -f pdf, png, or jpg");
            return ExitCode::from(2);
        }
    };
    let result = std::fs::read_to_string(file)
        .map_err(crate::Error::from)
        .and_then(|html| {
            let mut r = Renderer::new(RenderOptions {
                backend,
                ..Default::default()
            })?;
            r.render(&html, output, fmt, 85)
        });
    match result {
        Ok(()) => {
            println!("{} -> {}", file.display(), output.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_doctor(backend: BackendChoice, fix: bool) -> ExitCode {
    match Renderer::new(RenderOptions {
        backend,
        ..Default::default()
    }) {
        Ok(r) => {
            let info = r.info();
            println!("Backend:  {}", info.name);
            println!("Engine:   {}", info.executable);
            println!("Control:  {}", info.control);
            if info.name == "chrome" {
                println!(
                    "Version:  {} (need {}+)",
                    info.product,
                    browser::MIN_VERSION
                );
            } else if info.name == "firefox" {
                println!(
                    "Version:  {} (need {}+)",
                    info.product,
                    browser::FIREFOX_MIN_VERSION
                );
            } else {
                println!("Version:  {}", info.product);
            }
            println!("OK: ready to convert PDF, PNG, and JPG.");
            if cfg!(target_os = "macos")
                && let Some(home) = dirs::home_dir()
            {
                let installed = integrations::macos_installed_at(&home);
                let shown = integrations::macos_quick_action_enabled() == Some(true);
                if fix && !(installed && shown) {
                    match integrations::install_macos() {
                        Ok(_) => println!(
                            "Finder:   Quick Action \"{}\" fixed: right-click an .eml or .msg file -> \
                             Quick Actions",
                            integrations::ACTION_NAME
                        ),
                        Err(e) => eprintln!("Finder:   could not fix the Quick Action: {e}"),
                    }
                } else if !installed {
                    println!("Finder:   Quick Action not installed (run `doteml doctor --fix`)");
                } else if !shown {
                    println!(
                        "Finder:   Quick Action \"{}\" installed but hidden from the right-click \
                         menu (run `doteml doctor --fix`, or turn it on under Extensions -> \
                         Finder in System Settings)",
                        integrations::ACTION_NAME
                    );
                } else {
                    println!(
                        "Finder:   Quick Action \"{}\" installed",
                        integrations::ACTION_NAME
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_verify(pdfs: &[PathBuf], extract: Option<&Path>, json: bool) -> ExitCode {
    let mut code = ExitCode::SUCCESS;
    let mut reports = Vec::new();
    for pdf in pdfs {
        let report = match verify::verify_pdf(pdf) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{}: {e}", pdf.display());
                code = ExitCode::from(2);
                continue;
            }
        };
        if let Some(target) = extract {
            let dest = if target.is_dir() {
                verify::extract_destination(target, &report.embedded_file_name)
            } else {
                Ok(target.to_path_buf())
            };
            match dest {
                Err(e) => {
                    eprintln!("{}: {e}", pdf.display());
                    code = ExitCode::FAILURE;
                }
                // One exclusive create (O_EXCL, O_NOFOLLOW on Unix): a file or a
                // symlink that appears at `dest` after a separate check cannot
                // be written through.
                Ok(dest) => match write_exclusive(&dest, &report.eml) {
                    Ok(()) => {
                        if !json {
                            println!("extracted {}", dest.display());
                        }
                    }
                    Err(e) => {
                        let text = e.to_string();
                        if text.contains(&dest.display().to_string()) {
                            eprintln!("{}: {text}", pdf.display());
                        } else {
                            eprintln!("{}: {text}", dest.display());
                        }
                        code = ExitCode::FAILURE;
                    }
                },
            }
        }
        if !report.ok && code == ExitCode::SUCCESS {
            code = ExitCode::FAILURE;
        }
        if !json {
            print_report(&report);
        }
        reports.push(report);
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&reports).unwrap_or_default()
        );
    }
    code
}

fn mark(ok: bool) -> &'static str {
    if ok { "OK" } else { "MISMATCH" }
}

fn print_report(r: &verify::VerifyReport) {
    println!("{}", r.pdf.display());
    println!(
        "  embedded:   {} ({} bytes)",
        r.embedded_file_name,
        crate::html::thousands(r.embedded_size)
    );
    println!(
        "  sha256:     {} recorded",
        r.recorded_sha256.as_deref().unwrap_or("(none)")
    );
    println!(
        "              {} computed  {}",
        r.computed_sha256,
        mark(r.hash_matches)
    );
    for c in &r.header_checks {
        if c.recorded.is_empty() && c.parsed.is_empty() {
            continue;
        }
        let label = c
            .key
            .trim_start_matches("Email")
            .replace("MessageID", "Message-ID");
        println!(
            "  {:<11} {}  {}",
            format!("{label}:"),
            c.recorded,
            mark(c.matches)
        );
        if !c.matches {
            println!("  {:<11} {}  (from the embedded file)", "", c.parsed);
        }
    }
    if r.ok {
        println!("VERIFIED: the PDF carries its source email unchanged.");
    } else {
        println!("FAILED: the PDF and its embedded email do not match.");
    }
}

fn run_install() -> ExitCode {
    let result = if cfg!(target_os = "macos") {
        integrations::install_macos().map(|p| {
            (
                p,
                "Right-click .eml or .msg files -> Quick Actions -> Convert EML to PDF",
            )
        })
    } else if cfg!(windows) {
        integrations::install_windows_sendto().map(|p| {
            (
                p,
                "Right-click .eml or .msg files -> Send to -> Convert EML to PDF",
            )
        })
    } else {
        integrations::install_linux().map(|p| {
            (
                p,
                "Right-click .eml or .msg files -> Open With -> Convert EML to PDF",
            )
        })
    };
    match result {
        Ok((path, hint)) => {
            println!("Installed: {}", path.display());
            println!("{hint}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_uninstall() -> ExitCode {
    let result = if cfg!(target_os = "macos") {
        integrations::uninstall_macos()
    } else if cfg!(windows) {
        integrations::uninstall_windows_sendto()
    } else {
        integrations::uninstall_linux()
    };
    match result {
        Ok(()) => {
            println!("Removed.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(args: &[&str]) -> Vec<String> {
        route_default(args.iter().map(OsString::from).collect())
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect()
    }

    #[test]
    fn routes_files_and_options_to_convert() {
        assert_eq!(route(&["doteml", "a.eml"]), ["doteml", "convert", "a.eml"]);
        assert_eq!(
            route(&["doteml", "-f", "png", "a.eml"]),
            ["doteml", "convert", "-f", "png", "a.eml"]
        );
        assert_eq!(route(&["doteml", "doctor"]), ["doteml", "doctor"]);
        assert_eq!(route(&["doteml", "--version"]), ["doteml", "--version"]);
        assert_eq!(route(&["doteml"]), ["doteml"]);
    }
}
