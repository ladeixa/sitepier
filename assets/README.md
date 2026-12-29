# SitePier Icon Assets & Brand Policy

SitePier does **not** bundle proprietary trademark logos inside this repository. Instead, it fetches verified official brand SVG assets on demand at installation time, validates them, caches them locally in `${XDG_CACHE_HOME:-~/.cache}/sitepier/icons/`, and converts them to PNG locally.

## Official Predefined Icon Sources

| Application | Primary Source | Fallback Source |
|---|---|---|
| **YouTube** | `https://upload.wikimedia.org/wikipedia/commons/e/ef/YouTube_full-color_icon_%282024%29.svg` | `https://upload.wikimedia.org/wikipedia/commons/0/09/YouTube_full-color_icon_%282017%29.svg` |
| **YouTube Music** | `https://upload.wikimedia.org/wikipedia/commons/6/6a/Youtube_Music_icon.svg` | Generated fallback (marked unofficial) |
| **WhatsApp** | `https://upload.wikimedia.org/wikipedia/commons/6/6b/WhatsApp.svg` | Generated fallback (marked unofficial) |
| **Microsoft Outlook** | `https://res-1.cdn.office.net/files/fabric-cdn-prod_20251008.001/assets/brand-icons/product/svg/outlook_48x1.svg` | `https://upload.wikimedia.org/wikipedia/commons/d/df/Microsoft_Office_Outlook_%282018%E2%80%93present%29.svg` |
| **Monkeytype** | `https://raw.githubusercontent.com/monkeytype-hub/monkeytype-icon/master/monkeytype-icon/svg/serika_dark.svg` | `https://raw.githubusercontent.com/monkeytypegame/monkeytype/master/frontend/static/images/favicon/android-chrome-512x512.png` |

## Security & Validation

Before any downloaded SVG is cached or rasterized:
1. Size is bounded (`<= 2 MiB` for SVG, `<= 4 MiB` for PNG).
2. Content is validated as UTF-8 containing a complete `<svg>...</svg>` root.
3. Active/dangerous constructs (`<script`, `javascript:`, `<foreignObject`, inline `on*=` handlers, `<!ENTITY`) are strictly rejected.
4. The SVG must parse cleanly with `resvg::usvg` before acceptance.

## Unofficial Fallback Disclosure

If a system is offline or an upstream brand asset URL is unreachable (and `icons.allow_generated_fallback = true`), SitePier generates a deterministic geometric vector fallback icon and explicitly tags the installation as **`Unofficial generated fallback`** in the TUI inspector, CLI `list`, and `sitepier doctor`.
