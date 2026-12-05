# Verify

Every PDF carries:

- the original `.eml` or `.msg` as an attachment (visible in Acrobat, Preview, and `pdfdetach`)
- its SHA-256 and size in the document properties
- the email's From, To, Cc, Date, and Message-ID in the document properties, and printed on the page

```console
$ doteml verify booking.pdf
booking.pdf
  embedded:   booking.eml (39,326 bytes)
  sha256:     3b65897b7cb1c8e4015c358dfcf0bd22433506585e11fcc2af65b9d3a6d8d538 recorded
              3b65897b7cb1c8e4015c358dfcf0bd22433506585e11fcc2af65b9d3a6d8d538 computed  OK
  From:       Northwind Ferries <bookings@northwind.example>  OK
  To:         Sam Rivera <sam@example.com>  OK
  Date:       Fri, 04 Dec 2026 09:12:40 -0600  OK
  Message-ID: <nf-48213.20261204@northwind.example>  OK
VERIFIED: the PDF carries its source email unchanged.
```

`--extract <path>` writes the embedded file back out, under its own name. `--json` prints a machine-readable report. Exit codes: `0` verified, `1` mismatch, `2` not a doteml PDF.

This shows that the PDF, the email inside it, and the headers it prints are consistent. That catches corruption and a naive edit. It is not a signature. Someone can always regenerate a consistent PDF from a different email.

---

Back to the [README](../README.md).
