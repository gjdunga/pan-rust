# Best-effort desktop notifications

Desktop notifications are best-effort and never required. On Linux the app sends through D-Bus notifications. On Windows the app sends a Windows toast. When the notification service is missing, or D-Bus is not running, the app shows the event in the in-app status area and continues. D-Bus is not a dependency for any other feature: multiple-instance control uses a profile lock and a local socket or named pipe.

## Considered Options

- **Require D-Bus on Linux**: drops notifications on minimal systems and adds a hard runtime dependency.
- **No notifications**: misses a first-release feature.
