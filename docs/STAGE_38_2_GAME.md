# Stage 38.2: 2D/3D Game Engine Bindings

`salivo.std.game` is a small game layer on top of the Stage 38.1 desktop platform
(`salivo.std.desktop`): a game loop with real timing, frame-accurate input, 2D sprites with
transforms, a 2D camera, textures and BMP assets, 3D meshes with a perspective camera, depth
testing and GLSL shaders, and a scene of generation-checked entities. Every draw call reaches the
GPU through the window's OpenGL context. The module needs the Stage 3 compiler (the default for
`sf build` / `sf run`): it mutates `Game` and `Scene` values passed to functions, which Stage 3
shares by reference.

Verification: `python scripts/stage38_1_38_2.py` writes `STAGE_38_2_VERIFICATION_REPORT.json` and
`STAGE_38_2_MANIFEST.json`, independent of the 38.1 report.

## Layers

```
std/game.sal        Game (loop, time, input), sprites, camera2d, textures, meshes, shaders, camera3d, Scene
std/desktop.sal     windows, events, frames (Stage 38.1)
salivo_gfx_runtime.inc   the 38.2 rtsys* functions next to the 38.1 ones (same handle table, same contexts)
```

The game layer adds no window system, event loop or thread of its own. It reads 38.1 events and
does not parse OS messages.

## Game object

`gameNew(title, w, h)` opens a shown window; `gameOk` / `gameError` report failure (the error code
of `windowCreate`). `gameWindow` gives the 38.1 window handle, `gameRunning`, `gameFrameCount`,
`gameWidth` and `gameHeight` (updated by resize events) describe it, and `gameQuit` ends the loop at
the next `gameFrame` (the game's own quit action).

## Frame order

```
gameFrame(g)        poll window events (close, keys, mouse, focus, resize), update input edges, advance time
gameFixedSteps      optional fixed-timestep simulation
your update         uses gameDelta / input queries
gameBegin(g, c)     frameBegin + frameClear
draw calls          drawSprite, sceneDraw (2D); camera3d + drawMesh (3D)
gameEnd(g)          present (paced by vsync, so the loop does not spin)
```

When the window is closed, `gameFrame` returns false; the program leaves its loop and calls
`gameShutdown`.

## Time

- `gameDelta`: microseconds since the previous frame. 0 on the first frame and while paused; at
  most 250 ms (`gameSetMaxDelta`). Longer stalls (debugger, dragging the window) are dropped, not
  simulated.
- `gameTime`: sum of deltas (stops while paused).
- `gameFixedSteps(g, stepMicros)`: adds the delta to an accumulator and returns how many fixed
  steps to run, at most 5; when more are due the backlog is dropped (no spiral of death).
- Source: the QueryPerformanceCounter clock (`timeMicros`).

## Input

`keyHeld`, `keyPressed`, `keyReleased`, `mouseHeld`, `mouseClicked`, `pointerX`, `pointerY`,
`pointerDeltaX`, `pointerDeltaY`. Pressed / released / clicked are recorded per event, so a press
and release within one frame still counts once. Auto-repeat does not count as a press. After the
queue is drained, `gameFrame` reconciles held keys and buttons with the runtime's own state, so an
event dropped by a full queue cannot leave a key or button stuck (the repair counts as a press or
release). `mouseHeld` / `mouseClicked` are false for a button outside 1..3.

Focus policy: losing focus pauses the game (`gamePaused`, delta 0); 38.1 releases every held key
and button, so nothing stays stuck. Regaining focus resumes without a time jump.

## 2D

- `drawSprite(g, x, y, w, h, rotation, color, texture)`: a quad centered on (x, y). Model
  transform = translate(x, y) * rotate(rotation) * scale(w, h); rotation in degrees, clockwise on
  screen (y down). Color tints the texture (texture 0 = solid color).
- `camera2d(g, x, y, zoom, rotation)`: world point (x, y) at the window center, zoom x1000. Applies
  to the rest of the frame; `gameBegin` resets to pixel coordinates.

## Textures and assets

`textureCreate(g, w, h)` (sizes 1..GL_MAX_TEXTURE_SIZE, at most 64 M texels), `texturePixel`
(uploaded on next use), `textureLoad(g, path)` (uncompressed 24/32-bit BMP read directly; since
Stage 38.3 every other file goes to GDI+: PNG, JPEG, GIF, TIFF. -16 missing file, -17 not an image;
there is no fallback texture), `textureWidth`, `textureHeight`, `textureDestroy`. Textures use
nearest filtering and clamp to edge.

## Stage 38.3 additions

Documented in docs/STAGE_38_3_ENGINE.md: `drawRegion` (sprite-sheet cells, negative sizes mirror),
`cameraScreen` (screen pixels for a HUD), `SpriteAnim` with `animNew`, `animPlay`, `animReset`,
`animUpdate`, `animCell`, `animFrame`, `animDone`, `drawAnim`, and text with `fontLoad`, `drawText`,
`textWidth`, `textHeight`. Audio, physics, tile maps and the GUI are the separate modules
`salivo.std.audio`, `salivo.std.physics2d`, `salivo.std.tilemap` and `salivo.std.gui`.

## 3D

- `meshCreate`, `meshVertex(mesh, x, y, z, color, u, v)` (triangle list; positions milli-units,
  texture coordinates x1000), `meshCube`, `meshVertexCount`, `meshDestroy`. Vertices go to a GPU
  vertex buffer on first draw after a change. `drawMesh` returns -15 unless the vertex count is a
  non-zero multiple of 3 (whole triangles only). `meshCube` fails closed: if a vertex cannot be
  added it destroys the partial mesh and returns the error.
- `camera3d(g, eye xyz, target xyz, fov, near, far)`: right-handed look-at (up +Y) and perspective
  projection, computed in the runtime and loaded as real matrices; enables depth testing.
- `drawMesh(g, mesh, shader, x, y, z, rx, ry, rz, scale, color, texture)`: model = translate *
  rotateY * rotateX * rotateZ * scale (milli-units, degrees). Shader 0 renders vertex colors times
  the texture.
- Material = shader + tint + texture. `shaderCreate(g, vertex, fragment)` compiles and links GLSL
  (compatibility profile: `gl_Vertex`, `gl_Color`, `gl_MultiTexCoord0`,
  `gl_ModelViewProjectionMatrix`); optional uniforms `vec4 tint`, `sampler2D tex`, `int useTex`.
  A compile or link error returns -18 and `shaderLog()` has the driver's message; no default
  shader is substituted. `shaderDestroy` frees a program.
- Mixing: `drawSprite` under a 3D camera and `drawMesh` without one return -15.

## Scene and entities

`sceneNew`, `entityCreate`, `entityDestroy`, `entityAlive`, `entityPlace`, `entityMove`,
`entitySprite`, `entityRotate`, `entityX`, `entityY`, `sceneCount`, `sceneDraw`. An entity has a
transform and a sprite. Ids are `generation * 65536 + slot + 1`: destroying an entity frees the
slot, the next entity in that slot gets a new generation, and the old id is rejected (-10).
Destroying during iteration only marks the slot. A scene is plain Salivo data (no native
resources). `entitySprite` rejects a size outside 0..1048576 (-7) and a destroyed texture (-10)
at assignment; a texture of another window is caught by `sceneDraw` (-14). Parent/child hierarchies and an ECS are not implemented.

## Resource lifetime and shutdown

Textures, meshes and shaders belong to the game's window: using one with another window returns
-14, a destroyed one returns -10. `gameShutdown` stops the loop and destroys the window, which
destroys its textures, meshes and shaders first, then the context and the OS window. After
shutdown, `gameFrame` returns false and draw/create calls return -10; a second `gameShutdown` is a
no-op. If the destroy fails (-13 from another thread) the game keeps its window handle so
shutdown can be retried from the owning thread. Leak checks: `desktopStat(0..3)` live object counts and process heap measurements in the
tests.

## Supported, not implemented

| Feature | Status |
| :--- | :--- |
| Game loop, delta time, fixed timestep, input edges, pause on focus loss | Supported |
| 2D sprites, transforms, camera, textures, BMP loading | Supported |
| PNG/JPEG/GIF, sprite sheets, animation, fonts, audio, 2D physics, tile maps, GUI | Supported (Stage 38.3) |
| 3D meshes, perspective camera, depth, GLSL shaders, textured materials | Supported |
| Scene entities with generation ids | Supported |
| Windows (OpenGL 1.5/2.0 driver features) | Verified on the hardware named in the report |
| Linux, macOS, wasm32 | Unsupported (-12 / link error) |
| Networking, particles, PBR, scene serialization, editor, index buffers, parent/child transforms, rotated physics bodies | Not implemented (future) |

## Tests and evidence

- `tests/stage38_2/game_core.sal`: loop and timing, 2D/3D pixel checks (transforms, camera, zoom,
  textures, BMP, depth order, shader tint and texture), negative paths (invalid shader, missing
  and corrupt assets, wrong window, stale handles, wrong state), scene lifetime, 1000 texture and
  300 mesh create/destroy cycles with heap measurement, 2000 entities, 100 scene replacements,
  shutdown. Built and run at -O0..-O3 by the Stage 3 compiler.
- `tests/stage38_2/game_e2e.sal` with `scripts/desktop_e2e.py`: a running game captured through the
  OS while real input (held arrow key, Space, mouse click, minimize/restore, Alt+F4) changes its
  state; the sprite's on-screen position must follow.
- `examples/game/*.sal`: built, shown, captured and closed with a real `WM_CLOSE`.
