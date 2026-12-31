# Spellcheck with a pure-Rust engine on both systems

Spellcheck must work the same on Linux and Windows. We use a pure-Rust spellcheck engine with bundled dictionaries. The first dictionary is English. Users can add Hunspell dictionaries in settings. The app does not use a system spellchecker, so Windows needs no extra service and Linux needs no Hunspell package.

## Consequences

The exact crate is picked under ADR 0005. Dictionary files ship with the app, so spellcheck works offline.
