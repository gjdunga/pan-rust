# HTML articles show as styled text

egui has no HTML view. We parse HTML in articles with a pure-Rust parser and show it as styled text in the article view. Links open in the system browser or a user-selected browser (ADR 0013). No WebView or browser engine is added.

## Considered Options

- **WebView2 on Windows and WebKitGTK on Linux**: full HTML, but adds a large platform dependency and separate code paths.
- **Plain text only**: simpler, but drops a first-release feature.
