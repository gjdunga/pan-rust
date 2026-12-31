# Pan RS

Usenet newsreading domain for the Rust port of the GNOME Pan newsreader.

## Language

**Article**:
A single Usenet message, with headers and a body.
_Avoid_: post, message.

**Header Block**:
The headers at the top of an **Article**, before the empty line and the body.
_Avoid_: header, meta.

**Newsgroup**:
A named discussion group on a Usenet **Server**.
_Avoid_: group.

**Server**:
A Usenet news server that Pan connects to over NNTP.
_Avoid_: host, account.

**Article Number**:
The number that identifies an **Article** in one **Newsgroup** on one **Server**.
_Avoid_: id, article id.

**Message-ID**:
The identifier of an **Article** that is the same on every **Server**, used in **NZB** files.
_Avoid_: article id, id.

**Article Count**:
A number of articles. It is not an **Article Number**.
_Avoid_: count.

**Range**:
An inclusive span of consecutive **Article Numbers**, from low to high.
_Avoid_: interval, span.

**Xref**:
The set of **Xref Targets** for one **Article**, usually read from the `Xref:` header.
_Avoid_: cross-reference.

**Xref Target**:
One location of an **Article**: a **Server** name, a **Newsgroup** name, and an **Article Number**.
_Avoid_: xref entry, reference.

**PAR2**:
A set of parity files for a set of **Articles** that hold files. It finds and repairs missing or damaged parts.
_Avoid_: parity archive, repair file.

**NZB**:
A file that lists the **Message-IDs** of the **Articles** that hold one set of files on a **Server**.
_Avoid_: index file, download file.

**Connection Limit**:
The maximum number of NNTP connections pan-rs opens to one **Server** at the same time.
_Avoid_: max connections, throttle.
