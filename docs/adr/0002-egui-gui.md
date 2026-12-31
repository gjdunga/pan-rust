# eframe/egui for the GUI

The desktop app targets Linux and Windows. We decided to use `eframe`/`egui` for the GUI on both systems.

## Considered Options

- **GTK via `gtk-rs`**: closest to GNOME Pan, but needs a GTK runtime shipped in the Windows installer.
- **Slint**: portable, but a different widget and layout model and a heavier build.

## Consequences

The GUI redraws from snapshots sent by background tasks, which fits the Tokio-backed core. Pan's GTK widgets and dialog layout must be rebuilt in egui.
