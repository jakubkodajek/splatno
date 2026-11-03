# splatno-desktop

Placeholder for the Tauri 2 desktop app (screens, approvals, settings).

It is not a workspace member yet, so the core and CLI build on any machine
without the WebView system libraries Tauri needs. The GUI milestone adds
`src-tauri/` (Rust commands that call `splatno-core::service`) and the
TypeScript frontend here, and adds `apps/splatno-desktop/src-tauri` to the
workspace members.

Rules carried over from the spec:

- No business logic in TypeScript. The frontend calls Tauri commands; the
  commands call `splatno_core::service` with `Actor::Gui`.
- Core returns error codes, never sentences. The frontend translates them.
- Tauri capabilities are limited to what the frontend actually calls.
