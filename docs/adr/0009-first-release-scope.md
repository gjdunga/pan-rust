# First release has full Pan features plus PAR2 and NZB

The first release is not a reduced build. It includes all Pan features: multiple servers, TLS, subscriptions, header fetch, thread view, article read, read/delete state, scores, filters and rules, binary decode (yEnc, MIME, uuencode), attachments, posting, replying and posting queue, task manager, offline cache, Pan import, PGP sign and encrypt, spellcheck, notifications, embedded HTML, custom actions, keyboard bindings, and multiple instances. It also adds **PAR2** verify and repair, and **NZB** download jobs.

Linux-only Pan integrations use cross-platform parts: the OS keyring replaces libsecret, and a profile lock plus local IPC replaces D-Bus multiple-instance control.
