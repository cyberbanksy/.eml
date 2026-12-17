# Usage

```bash
doteml message.eml                          # -> message.pdf (US Letter)
doteml file.msg                             # Outlook .msg, same outputs
doteml --page-size a4 --orientation landscape message.eml
doteml --extract-attachments message.eml    # attachments in message_attachments/
doteml -f png message.eml                   # -> message.png
doteml -f jpg -q 70 *.eml                   # batch, JPG quality 70
doteml -f html message.eml                  # standalone HTML, images inlined
doteml inbox -o out --recursive             # a directory of .eml and .msg files
doteml --no-remote-images x.eml             # contact nothing
doteml --allow-trackers x.eml               # also load tracking pixels
doteml verify message.pdf                   # check the PDF against the email embedded in it
```

`eml2pdf`, `eml2png`, `eml2jpg`, and `eml2html` are installed as shortcuts.

## Options

```text
doteml [OPTIONS] <FILES>...

  -f, --format <pdf|png|jpg|html>              Output format [default: pdf]
  -o, --output <PATH>                          Output file, or a directory for a directory input
  -q, --quality <1-100>                        JPG quality [default: 85]
      --page-size <letter|a4|legal|a3|a5>      PDF paper [default: letter]
      --orientation <portrait|landscape>       PDF orientation [default: portrait]
      --extract-attachments [<DIR>]            Write non-inline attachments (see Output)
      --recursive                              Descend into subdirectories
      --no-remote-images                       Do not load web images or styles
      --allow-trackers                         Also load tracking pixels
      --remote-images <all|block-trackers|none>
                                               all loads pixels; none contacts nothing.
                                               With no value, same as all. Default is block-trackers
      --backend <auto|chrome|webkit|firefox>   Rendering engine [default: auto]
  -V, --version / -h, --help
```

A failed file is reported and the batch continues. The exit code is non-zero if anything failed.

By default, real pictures are fetched and shown, and tracking pixels are not. `--remote-images` with no value, or `--allow-trackers`, loads the pixels too. The last of `--remote-images`, `--allow-trackers`, and `--no-remote-images` wins.

## Output

Every file starts with a header block: Subject, From, To, Cc, Bcc, Reply-To, Date, Message-ID, and a list of attachments (name and size). Inline `cid:` images are embedded. Headers are shown as written in the email, except that Unicode direction-override characters are removed from the display. Those characters are used to disguise addresses.

The header block is written by doteml from the parsed headers. The message body is rendered below it, kept apart from the header with scripts off, so the email cannot draw over the header or restyle it. Anything the email itself says, including a fake "From:" line in the body, appears below that block.

Attachments other than the email itself are not rendered. Inline `cid:` images stay in the page. `--extract-attachments` writes the other attachments (the ones named in the header) to `<output-name>_attachments` next to the output, or to a directory you pass. A name from the email is reduced to one file name. Control characters and path separators are removed. Windows device names such as `CON` and `COM1` are prefixed. The file is mode 0600. A symlink is not followed, and a file that is already there is not replaced: a different file with that name is an error, and one with the same contents is left as it is, so converting the same email twice works. Two attachments that reduce to the same name become `name` and `name-2`. A new attachment directory is mode 0700. With several emails and one directory, each email gets a subdirectory so the files do not collide. The check that the result stays inside that directory is the same one `verify --extract` uses. This works for `.eml` and `.msg`.

## Limitations

A forwarded message is listed as an attachment. It is not rendered. Other attachments are the same: the page shows the name and size, and does not open the file. Keep the `.eml` or `.msg`, run `doteml verify --extract`, or pass `--extract-attachments`, if you need them.

An attached `.msg` is listed and not opened. `winmail.dat` is listed and not unpacked. RTF that is not encapsulated HTML becomes text. Pictures inside that RTF are not drawn.

Real pictures load by default. Tracking pixels of the kinds described in the [security model](security-model.md) do not. `--no-remote-images` contacts nothing. The right-click action uses the default and does not take that flag. A picture whose URL is unique to the recipient is still fetched, and that request can tell the sender the mail was opened.

Files larger than 100 MB are refused. Inline images over 25 MB are omitted. JPG output fails when the email is taller than 65,535 pixels. JPEG cannot store a larger dimension. Use `-f png` or `-f pdf`.

`doteml verify` checks this PDF against the email stored in it. It does not prove who sent the message.

A directory of `.eml` and `.msg` files needs `-o OUTPUT_DIR` (`doteml inbox -o out`). Subdirectories are included with `--recursive`. Files that are not `.eml` or `.msg` are skipped. Symlinks are not followed. The output keeps the relative path (`inbox/sub/a.eml` becomes `out/sub/a.pdf`), and an existing output file is replaced, the same as a single-file conversion. Two inputs never share an output: `a.eml` and `a.msg` in one directory become `a.eml.pdf` and `a.msg.pdf`, and two input directories with the same name become `inbox-1` and `inbox-2` under the output directory. When anything fails, doteml prints `converted N, failed M` and exits non-zero. One browser is reused for the whole directory; conversions run one after another.

---

Back to the [README](../README.md).
