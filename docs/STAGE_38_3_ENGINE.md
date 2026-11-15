# Stage 38.3: Game Engine Layer

Stage 38.3 turns the Stage 38.1 window/canvas and the Stage 38.2 game layer into a small 2D engine:
PNG/JPEG/GIF images, sprite sheets and frame animation, TrueType text, sound effects and music, 2D
physics with tile-grid collision, tile maps and an immediate-mode GUI. A complete platformer
(`examples/game/game_platformer.sal`) uses all of it.

Everything uses what Windows already ships. No third-party code is vendored and no link library is
added:

| Feature | Backend | Loaded |
| --- | --- | --- |
| PNG, JPEG, GIF, TIFF | GDI+ (`gdiplus.dll`) | on first non-BMP `textureLoad` |
| Fonts | GDI glyph rasterizer into an OpenGL texture atlas | per `fontLoad` |
| Audio | MCI (`winmm.dll`) with the DirectShow decoders | on first `soundLoad` |
| Physics, animation, tile maps, GUI | pure Salivo (integer math, deterministic) | - |

The modules need the Stage 3 compiler (the default for `sf build` / `sf run`), like
`salivo.std.game`.

Verification: `python scripts/stage38_3.py` writes `STAGE_38_3_VERIFICATION_REPORT.json` and
`STAGE_38_3_MANIFEST.json`. Test and example assets come from `python scripts/gen_engine_assets.py`.

## Layers

```
std/gui.sal          Gui: panels, labels, buttons, progress bars (screen space)
std/tilemap.sal      Tilemap: cells, text levels, culled drawing, physics attachment
std/physics2d.sal    World: boxes, circles, contacts, materials, sensors, ray casts, tile grid
std/audio.sal        sounds (MCI)
std/game.sal         + drawRegion, cameraScreen, SpriteAnim, fonts and text (38.3 additions)
salivo_gfx_runtime.inc   + rtsysdrawregion, rtsyscamscreen, rtsysfont*, rtsystext*, rtsyssound*, GDI+ loader
```

## Images and sprite sheets (`salivo.std.game`)

- `textureLoad(g, path)` reads uncompressed 24/32-bit BMP itself and hands every other file to
  GDI+: PNG (with alpha), JPEG, GIF (first frame) and TIFF. -16 missing, -17 not an image.
- `drawRegion(g, x, y, width, height, rotation, color, texture, sx, sy, sw, sh)` draws the texel
  rectangle (sx, sy, sw, sh) as a quad centered on (x, y). A negative width or height mirrors the
  image (facing left). -7 when the rectangle leaves the texture, -10 for texture 0.
- `cameraScreen(g)` returns to screen pixels for the rest of the frame, dropping a 2D or 3D camera.
  Draw the HUD after it.

## Animation (`salivo.std.game`)

`SpriteAnim` plays a clip of cells of a sprite sheet cut into frameW x frameH cells (row-major,
numbered from 0).

- `animNew(texture, frameW, frameH, first, count, fps, looping)`: a clip of count cells from
  first. fps 0 holds the first frame.
- `animUpdate(a, dt)` advances by dt microseconds (`gameDelta`); negative time is ignored. A clip
  that does not loop ends (`animDone`) once its last frame has shown for a full frame time, and
  holds that frame.
- `animPlay(a, first, count, fps, looping)` switches clips. Playing the clip already running
  changes nothing, so it can be called every frame. `animReset` restarts.
- `animCell(a)` is the sheet cell shown; `animFrame(a)` the index inside the clip.
- `drawAnim(g, a, x, y, width, height, rotation, color, flip)` draws the current cell; `flip`
  mirrors it horizontally. -7 when the cell lies outside the sheet.

## Fonts and text (`salivo.std.game`)

- `fontLoad(g, source, size)`: source is a `.ttf` / `.otf` / `.ttc` file or an installed family
  name ("Arial", "Consolas", "Segoe UI"); size is the em height in pixels (4..256). A file's family
  name is read from its `name` table and the file is registered privately for the process. If GDI
  would substitute another face the call fails: -16 for a missing file or an unknown family, -17 for
  an unreadable font file, -7 for a bad size or empty source.
- Code points 32..255 (Latin-1) are rasterized, antialiased, into a texture atlas owned by the
  game's window. A font is a texture: `textureDestroy` frees it and `gameShutdown` destroys it with
  the window. Other code points draw as `?`. No kerning or shaping.
- `drawText(g, font, text, x, y, color)` draws UTF-8 text with its top-left at (x, y); a newline
  starts a line. It returns the width of the widest line in pixels. -7 for a texture that is not a
  font, -15 outside a frame or under a 3D camera.
- `textWidth(font, text)`: widest line in pixels. `textHeight(font, text)`: lines x line height
  ("" is one line).

## Audio (`salivo.std.audio`)

| Function | Meaning |
| --- | --- |
| `soundLoad(path)` | opens WAV, MP3 or any format a DirectShow decoder reads; -16 missing, -17 not decodable |
| `soundPlay(s)` / `soundLoop(s)` | plays from the start, once or repeating until stopped |
| `soundStop(s)` | stops and rewinds |
| `soundSetVolume(s, v)` / `soundVolume(s)` | volume 0..1000 (default 1000) |
| `soundPlaying(s)` | true while playing |
| `soundLength(s)` / `soundPosition(s)` | milliseconds |
| `soundDestroy(s)` | closes; -10 afterwards |

The OS mixes any number of sounds. One sound plays one instance at a time: load an effect twice to
let two pickups overlap (the platformer does). Latency is tens of milliseconds. Sounds are not tied
to a window; they are generation handles like windows and textures (`desktopStat(7)` counts live
sounds) and follow the platform-thread rule (-13 elsewhere).

## 2D physics (`salivo.std.physics2d`)

Units: pixels for positions and sizes (kept in milli-pixels inside), pixels per second for
velocity, pixels per second squared for gravity, microseconds for time, x1000 for restitution and
friction. y grows downward.

- `worldNew(gravityX, gravityY)`, `worldSetGravity`, `worldStep(w, dt)` (0..1000000 us; step at a
  fixed rate with `gameFixedSteps`), `worldCount`.
- Bodies: `bodyBox(w, x, y, width, height, dynamic)` and `bodyCircle(w, x, y, radius, dynamic)`
  (centered on x, y), `bodyDestroy`, `bodyAlive`. Ids carry a generation: a destroyed id is -10
  forever. Static bodies never move; dynamic bodies share one mass.
- State: `bodyX`, `bodyY` (center), `bodyVX`, `bodyVY`, `bodyGrounded` (something held the body up
  during the last step), `bodySetPosition`, `bodySetVelocity`.
- `bodySetMaterial(w, id, restitution, friction)`: 0..1000 each, defaults 0 and 500. A contact
  bounces with the larger restitution (impacts slower than 50 px/s do not bounce, so resting bodies
  do not jitter) and uses Coulomb friction with the geometric mean of the two frictions (a
  frictionless body slides on anything).
- `bodySetSensor(w, id, true)`: overlaps without colliding. `bodiesOverlap(w, a, b)` reports any
  overlap, sensors included (pickups, triggers).
- `worldRaycast(w, x0, y0, x1, y1)`: the nearest non-sensor body the segment hits (0 for none);
  `rayHitX`, `rayHitY`, `rayHitFraction` (x1000 along the segment). A segment starting inside a body
  hits it at fraction 0.
- Tile grid: `worldSetGrid(w, cols, rows, tileW, tileH)` and `worldGridSet(w, col, row, solid)`
  (or `tilemapAttach`). A dynamic body moves along x and then along y, swept cell by cell against
  solid cells: it never tunnels through a tile at any speed and never catches on the seams between
  tiles. Against the grid a body uses its own friction and restitution; a circle uses its bounding
  box.

Step order: gravity, motion (grid sweep when a grid is set), then every colliding pair is separated
and receives restitution and friction impulses.

Limits: axis-aligned boxes and circles only, no rotation or joints, O(n^2) body pairs per step and
no swept body-body test. That is fine for a few hundred bodies at a fixed step; level geometry
belongs in the tile grid.

## Tile maps (`salivo.std.tilemap`)

- `tilemapNew(cols, rows, tileW, tileH)`; invalid sizes give a 0 x 0 map. `tilemapFromText(text,
  legend, tileW, tileH)`: one line per row; the character at position k of legend becomes tile k + 1,
  every other character is empty.
- `tileSet`, `tileGet` (-7 outside), `tileAt(m, x, y)` (tile under a world pixel, 0 outside),
  `tileCol`, `tileRow`, `tilemapCols`, `tilemapRows`, `tilemapWidth`, `tilemapHeight`.
- `tilemapDraw(g, m, tileset, tilesetCols, camX, camY, zoom, color)`: draws only the cells visible
  through a camera centered on (camX, camY) at zoom (unrotated). Tile n shows frame n - 1 of the
  tileset; tileset 0 draws solid squares. Returns the tiles drawn. Use even tile sizes for seamless
  edges (a tile is a quad centered on its cell).
- `tilemapAttach(m, w)`: the map's non-zero tiles become the world's solid grid. Attach again after
  editing tiles that bodies should feel.

## GUI (`salivo.std.gui`)

Immediate mode, drawn in screen pixels:

```
guiBegin(ui, g)                       screen space + the game's mouse (pointerX/Y, left button)
if (guiButton(ui, g, 1, "Play", ...)) { ... }   true on the frame a click completes
guiLabel / guiPanel / guiProgress
guiEnd(ui)
```

- `guiNew(font)` (font 0 draws no text), `guiTheme(ui, panel, normal, hover, pressed, text, bar)`.
- `guiButton(ui, g, id, label, x, y, width, height)`: a click needs a press on the button and the
  release over it; dragging off cancels. Ids must be non-zero and stable.
- `guiPanel(ui, g, x, y, width, height)`, `guiLabel(ui, g, text, x, y)` (returns the width),
  `guiProgress(ui, g, x, y, width, height, value, maximum)` (-7 when maximum <= 0).
- `guiInput(ui, mx, my, held, clicked)` feeds the mouse directly (tests, gamepads, remapped input).

## The platformer

`examples/game/game_platformer.sal`: a 40 x 12 tile level from text with pits, an animated hero
(idle, run, jump; mirrored when facing left), spinning coins as sensors, jump and coin sounds,
looping music, a HUD drawn after `cameraScreen`, variable jump height, three lives, a time bonus and
a high-score screen with GUI buttons. The best score is kept in `platformer_highscore.txt`.

## Tests

- `tests/stage38_3/engine_core.sal` (110 checks, every optimization level): image formats with
  pixel read-back, regions and mirroring, screen space, fonts (metrics, glyph coverage, tint, file
  fonts, errors, create/destroy cycles), animation timing, the GUI state machine, audio (length,
  volume, playing, position, end, loop, two at once, errors, cycles), physics (free fall, resting,
  elastic and inelastic bounce, friction, circle exchange, sensors, ray casts, grid landing,
  tunnelling, wall sliding, handles), a deterministic platformer run, tile maps (text, lookups,
  drawing, culling, physics attachment) and lifetime after shutdown.
- `scripts/stage38_3.py` also drives the platformer with real OS input (Right moves the hero, Space
  jumps, Esc exits 0), captures it through the OS, and re-runs the 38.1 and 38.2 suites.
