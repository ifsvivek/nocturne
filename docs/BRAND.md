# Brand

How NOCTURNE looks, for contributors. The full story with pictures is the [brand book](../brand/NOCTURNE-Brand-Book.pdf); [DESIGN.md](DESIGN.md) says how the app applies it. NOCTURNE is its own brand: no Jellyfin name, colour or logo in it.

- Name: NOCTURNE, in capitals. Tagline: YOUR MEDIA. YOUR NIGHT. In a sentence: a native cinematic media experience for Linux.
- Look: a black room, one red light, controls made of glass. Quiet, cinematic, exact, yours.
- Two modes with the same tokens: dark (the default look) and light. One accent, red, which a user may swap for seven others. One glass switch.

## The mark

A disc of radius 28 in a 64-unit field, cut by verticals at x 20 and 44 and a diagonal that falls 3 for every 2 across, so the moon becomes an N. The red beam is what the upper cut took out, less a seam of 3. Clear space is 7 units on every side. The server's mark is the same drawing turned half a turn: the N stays an N and the light comes from below.

| Use | File in `brand/svg/` |
|---|---|
| On light or dark ground | `mark-positive`, `mark-negative` |
| Under 24 px | `mark-small-positive`, `mark-small-negative` (seam 2) |
| One ink, or on red | `mark-mono-black`, `mark-mono-white`, `mark-accent` (the upper cut stays open) |
| With the name | `lockup-horizontal-*` (at least 96 px wide), `lockup-stacked-*` (posters and splash screens, at least 160 px wide) |
| Server | `server-mark-*`, `server-lockup-*`, `server-icon` |
| App icon | `app-icon` (48 px and up), `app-icon-small` (16 to 32 px); PNGs in `brand/png/`, `brand/favicon.ico` |
| Link preview, banner, pattern | `social-card`, `banner`, `motif-phases`, `motif-phases-light`; rendered with grain as `brand/social-card-1200x630.png` and `brand/banner-1600x400.png` |

Do keep the mark in one flat ink plus the red beam, and give it a quiet ground. Don't add gradients, outlines, glows or shadows, recolour the beam in marketing, close the seam, stretch it, or rotate it (the half turn belongs to the server). Depth is allowed on the icon tile only. Inside the products the disc takes the text colour and the beam follows the user's accent; the app icon and marketing stay red.

## Files and generators

Nothing under `brand/` is edited by hand except these sources. After a change run the generator and commit what it writes; tests fail when a copy is stale.

| Source | Command | Writes |
|---|---|---|
| `brand/gen_tokens.py` (values), `brand/components.css`, `brand/look.js` | `python3 brand/gen_tokens.py` (`--check` only compares) | `tokens.json`, `tokens.css`, `contrast.json`, the dashboard's and the site's `tokens.css` and `look.js`, `crates/app/src/palette.rs` |
| `brand/gen_marks.py` | `python3 brand/gen_marks.py`, then `--png` | `brand/svg`, `brand/png`, favicons, cards, `packaging/` icons, the site's and the dashboard's copies, the app's two mark parts |
| `brand/book/` | `python3 brand/book/build.py` | `NOCTURNE-Brand-Book.pdf` |

The token script stops when a pair misses WCAG AA (4.5:1 for text, 3:1 for control outlines, focus rings and accent fills), measured on the worst surface it can sit on. Glass is measured over black and over a white poster.

## Tokens

| Token (CSS) | Dark | Light | Use |
|---|---|---|---|
| `--frame` | `#000000` | `#f7f7f8` | the canvas |
| `--surface`, `--raised` | `#101113`, `#1a1c20` | `#ffffff`, `#eeeff1` | cards; menus and overlays |
| `--control`, `--control-hover` | `#1a1c20`, `#24272c` | `#ffffff`, `#eeeff1` | filled controls |
| `--hairline`, `--hairline-strong` | `#26292e`, text 22 % | `#e0e2e6`, ink 22 % | decoration only |
| `--edge` | `#757a83` | `#747981` | the outline of a control (3:1) |
| `--text`, `--text-2` | `#f1f2f4`, `#969aa1` | `#101113`, `#555a62` | copy; `--text-3` equals `--text-2` |
| `--primary`, `--on-primary` | `#f1f2f4`, `#05070a` | `#101113`, `#ffffff` | the main button over a picture |
| `--accent`, `--accent-text`, `--on-accent` | `#dc2626`, `#f04f4f`, `#ffffff` | `#dc2626`, `#b91c1c`, `#ffffff` | fills; accent-coloured words; labels on the fill |
| `--ok`, `--warn`, `--danger` | `#5cc98a`, `#e3b341`, `#f87171` | `#17693e`, `#7a5200`, `#b0201f` | states, never decoration |
| `--hover`, `--selected`, `--track`, `--scrim` | | | row fills, progress track, modal scrim |

Also: `--accent-hover`, `--accent-pressed`, `--accent-tint` (12 %), `--glow` (35 %), `--ring` (focus), spacing `--s1` to `--s24`, radii `--r-xs` 4, `--r-control` 8, `--r-card` 10, `--r-panel` 12, `--r-pill`, `--shadow-raised`, `--shadow-overlay`, durations `--t-hover` 140, `--t-base` 220, `--t-slow` 300, `--t-image` 550 ms and `--ease-glass`.

- **Never write a raw colour** in a stylesheet or in Rust outside the generated files; tests check the dashboard and the site.
- **The accent is red, so it never means "good" and never means "error".** Success is `--ok`; destructive actions are outlined in `--danger` and named by their verb, never a filled accent button.
- **Accent budget**: rails, progress, focus, the star, one main action. If more than about a tenth of a screen is red, take some out.
- **Accents**: red, blue, violet, teal, green, amber, rose, graphite. Only the fill is chosen; the rest is derived for both modes.

### Modes, accent and glass on the web

`tokens.css` uses `light-dark()`: the mode follows the system unless `<html data-theme="light">` or `"dark"` fixes it, `data-accent` picks an accent (on any element) and `data-glass="off"` swaps glass for solid surfaces without moving anything. `look.js` sets these before the first paint from localStorage (`nocturne.theme`, `nocturne.accent`, `nocturne.glass`) and wires buttons with `data-look`. Without a choice, glass is off for people who ask for reduced transparency or motion. A picture and everything drawn on it stays dark in both modes: give that section `color-scheme: dark` and set its `color` again. In light mode a hero picture ends in a clean edge; it never fades to white.

In the app: `Palette::dark(accent, glass)` and `Palette::light(accent, glass)` in `theme.rs`, chosen in Settings > Appearance (`mode`, `accent` and `glass` in the settings file) and switched while the app runs. The mode follows the desktop unless the user picks one; without a choice, glass is off when the desktop asks for less motion. How the app draws them: [DESIGN.md](DESIGN.md).

### Component classes

In `tokens.css`, for the dashboard and the site:

| Class | What it is |
|---|---|
| `.glass` | A control that floats over a picture: 82 % sheet, sheen, lit edge, blur. Use `--glass-text` and `--glass-text-2` on it. Never for text panels, never glass on glass. |
| `.glass-strong` | The same sheet over an opaque base, for menus and sheets that carry text |
| `.pill` | A 44 px button shape; combine with `.glass` or a fill |
| `.card-poster` | A link with `.frame > img` (2:3) and the title below; the picture grows 6 % on hover, the frame takes the focus ring |
| `.rail-title` | A section title with the accent rail before it |
| `.mark` | The mark from two mask files (`--mark-disc`, `--mark-beam`), text colour and accent |
| `.look`, `.look-modes`, `.look-accents`, `.look-glass` | The mode, accent and glass controls |

## Type

- **Inter** (SIL OFL 1.1) for everything. Film titles and heroes: weight 800, uppercase, tracking -0.03em, line height 0.95, one per screen. Section titles: 24 px semibold with the rail. Text: 15 px. Sentence case everywhere else, no tracked capitals except the tagline.
- **JetBrains Mono** (SIL OFL 1.1) for data you could copy: codecs, addresses, logs. Never for sentences.
- The site serves a Latin subset of Inter (`website/src/lib/fonts/`, licence beside it). The dashboard serves the same file (`crates/server/web/inter.woff2`). The app names Inter and falls back to Noto Sans, which it bundles. The wordmark is outlined, so it needs no font.

## Pictures

Start from black, leave half the frame empty, use one light and one red thing, and build from the mark's parts: disc, beam, horizon, seat. Fine film grain on pictures, never on interface surfaces. No neon or purple gradients, no stock photos, no real film posters; screenshots come from the generated demo library.
