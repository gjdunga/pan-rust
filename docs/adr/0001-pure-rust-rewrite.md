# Pure Rust rewrite

Pan is about 67,000 lines of C/C++ built on GTK3, GMime, WebKitGTK, GnuTLS, and uulib. We target both Linux and Windows. We decided to rewrite Pan in pure Rust, using the upstream C++ code only as a reference. The C++ code is not built or linked into the Rust workspace.

## Considered Options

- **FFI bindings to the C++ core**: keeps the C++ code, but keeps GTK3, GMime, GnuTLS, and uulib, and makes Windows builds much harder.
- **Piece-by-piece C replacement**: two build systems and mixed memory models for the life of the project.

The port stays under GPL-2.0-or-later, the license of Pan.
