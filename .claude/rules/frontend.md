---
paths:
  - "apps/splatno-desktop/src/**"
---

# Desktop frontend rules

- No business logic in TypeScript: totals, VAT, validation, overdue status
  and dashboard figures come from core through commands.
- `src/lib/api.ts` is the only file that calls `invoke`; types mirror Rust
  in `src/lib/types.ts`.
- Every string, and the wording of every core error code, lives in
  `src/lib/i18n/cs.ts`.
- No `{@html}`, no `innerHTML`, no inline `style="..."` (the CSP blocks
  it); use `style:` directives.
- Colours only from `styles/tokens.css`; no shadows, gradients or radius
  above 4 px. Text contrast at least 4.5:1 (`npm run check:contrast`).
- Every interactive element works by keyboard with a visible focus state;
  every input has a label; design loading, empty, error and locked states.
