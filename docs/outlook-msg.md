# Outlook .msg

`doteml file.msg` reads the OLE file and fills the same fields as an `.eml`: From, To, Cc, Bcc, Reply-To, Date, Message-ID, Subject, an HTML or plain body, inline images by content id, and the attachment list. An attached `.msg` is listed with the others (name and size) and is not opened. A directory conversion picks up `.msg` as well as `.eml`. Page size and orientation apply to `.msg` the same way.

A body stored only as compressed RTF is decompressed (MS-OXRTFCP). If that RTF is Outlook's encapsulated HTML (`\fromhtml`), that HTML is rendered. Otherwise the RTF becomes text. A bad checksum, an unknown compression type, or an uncompressed size over 100 MB drops the RTF body. Pictures and OLE objects inside the RTF are not drawn. Inline images still work when they are attachments with a content id.

Text uses the message code page, through the Encoding Standard. A code page that standard does not include, or that it treats as unsafe, is read as windows-1252. A `<meta charset>` in the HTML is used. MAPI times are UTC. When the file also has transport headers, the Date line keeps the zone from those headers.

An encrypted or rights-managed message shows only the body stored in the file. That body may be empty. `winmail.dat` is listed as an attachment and is not unpacked.

---

Back to the [README](../README.md).
