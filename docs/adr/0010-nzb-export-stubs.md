# NZB export to SABnzbd and NZBGet is a later upgrade

The first release downloads NZB jobs inside `pan-rs`. Export to external download clients (SABnzbd, NZBGet) comes in a later version. The NZB core module in `pan-core` will define an export interface with stub targets that return a "not supported yet" error in the first release. The TODO is tracked in issue #2.

## Considered Options

- **No export interface in the first release**: less code now, but a later change touches the NZB job model and the GUI.
- **Full export support in the first release**: adds network clients and settings for two external programs that are not required for the reading and download flow.

## Consequences

The GUI can show the export action as disabled until the next version. No HTTP client settings for SABnzbd or NZBGet ship in the first release.
