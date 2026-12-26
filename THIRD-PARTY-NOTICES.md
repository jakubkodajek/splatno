# Third-party notices

Splatno itself is under the [MIT licence](LICENSE). It contains the
following third-party material. Rust and npm dependencies are not listed
here; their licences are checked by `cargo deny` (`deny.toml`).

## Fonts

Embedded in invoice PDFs, in `crates/splatno-core/assets/fonts/`, each
under the SIL Open Font License 1.1:

- Inter: `OFL.txt`
- Source Serif 4: `OFL-SourceSerif4.txt`
- IBM Plex Mono: `OFL-IBMPlexMono.txt`

## Phosphor Icons

The icon paths in `apps/splatno-desktop/src/lib/icons.ts` come from
[Phosphor Icons](https://github.com/phosphor-icons/core).

```
MIT License

Copyright (c) 2023 Phosphor Icons

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Design skills for AI agents

`.claude/skills/landing-page-design/` and `.claude/skills/figma-designer/`
(and their generated copies) come from
[elayadesign/ai-design-skills](https://github.com/elayadesign/ai-design-skills);
see `.claude/skills/THIRD_PARTY.md`. The landing-page skill carries the
licence of the taste-skill parts it adapted in its own file.

```
MIT License

Copyright (c) 2026 Elaya

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## App icon and logo

The app icon and logo in `apps/splatno-desktop/src-tauri/icons/` were made
for this project and are covered by the MIT licence above.
