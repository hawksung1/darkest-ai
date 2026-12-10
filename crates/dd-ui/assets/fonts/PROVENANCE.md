# Embedded fonts: provenance

| File | Family / style | Version | SHA-256 |
|---|---|---|---|
| `Inter-Regular.otf` | Inter Regular (CFF outlines) | 4.0 (`head.fontRevision` 4.0) | `be6d709dcb730ddaf050cbdae6fe89bd56d5d14dc66885639bbf6f06bd03521b` |
| `Inter-SemiBold.otf` | Inter SemiBold (CFF outlines) | 4.0 | `bd68706b7bf8b3c580ae57685a2116bb1704b3a9998309ccfec7cd486f8a593e` |

- Upstream: The Inter Project Authors, <https://github.com/rsms/inter> (homepage <https://rsms.me/inter/>).
- Obtained from: the Debian package `fonts-inter` 4.0+ds-1 installed in the build sandbox (`/usr/share/fonts/opentype/inter/`), copied unmodified. The `+ds` repack only removes web fonts and docs from the upstream tarball (`Files-Excluded` in the package's copyright file); the `.otf` files are upstream's.
- License: SIL Open Font License 1.1, full text in `OFL.txt` next to this file. The Debian copyright file lists "OFL-1.1 and Apache-2.0" for upstream files; the font files themselves are OFL-1.1 (upstream `LICENSE.txt`). OFL allows bundling and embedding in software, including commercial software, as long as the fonts are not sold by themselves and `OFL.txt` travels with them. The fonts are unmodified, so the Reserved Font Name clause does not come into play.
- Coverage: Latin, Greek, Cyrillic. **No Hangul or CJK.** Korean text needs a fallback font: on Windows the overlay adds `%WINDIR%\Fonts\malgun.ttf` (Malgun Gothic, part of Windows, read at run time and never shipped) when it exists; see `docs/design/dd-hud.md` section 7.
- Why Inter: permissive license, good legibility at small sizes on dark backgrounds, compact (about 600 KB per style). Alternatives considered: DejaVu Sans (Bitstream Vera license, 750 KB), Noto Sans (OFL, larger).
