


# Stage 38.4: Hardware DirectX Raytracing (DXR) Engine Architecture & Specification

> **Status:** Specification & Engineering Plan  
> **Module Target:** `salivo.std.dxr`  
> **Underlying Platform:** Windows Direct3D 12 Raytracing (DXR) / `ID3D12Device5`  
> **Hardware Support:** NVIDIA RTX (Turing+), AMD Radeon RX (RDNA2+), Intel Arc (Alchemist+)  




## 1. Architectural Motivation & Laws

Salivo currently features a high-performance OpenGL-backed 2D/3D platform in [STAGE_38_1_DESKTOP.md](STAGE_38_1_DESKTOP.md), [STAGE_38_2_GAME.md](STAGE_38_2_GAME.md), and [STAGE_38_3_ENGINE.md](STAGE_38_3_ENGINE.md). While rasterization is fast, hardware ray tracing allows real-time photorealistic global illumination, reflections, contact shadows, and ambient occlusion computed directly by GPU Ray Tracing (RT) cores.

### Core Architectural Laws
1. **Zero External C Dependencies:** Direct3D 12 is built directly into Windows 10 (1809+) and Windows 11. All APIs are accessed via native COM interfaces in `d3d12.dll` and `dxgi.dll`. No external SDKs (Vulkan SDK, GLFW, SDL) are required.
2. **Zero-Underscore Type Law:** Every data type, struct, and enum must strictly use clean PascalCase without underscores (`RayDevice`, `AccelBlas`, `AccelTlas`, `RayPipeline`, `RayInstance`, `DxrError`).
3. **Stream Header Imports:** Canonical import syntax must be used: `><salivo.std.dxr::{RayDevice, AccelBlas, AccelTlas};`.
4. **Deterministic RAII Cleanup (`pub trait Drop`):** GPU virtual memory allocations, acceleration structures, descriptor heaps, and pipeline state objects must be automatically reclaimed upon scope exit via `impl Drop`.
5. **Handle Safety:** Handles use 32-bit generational checking (`generation * 65536 + slot + 1`), returning standard error codes on invalid use (`-10` stale, `-14` cross-device mismatch, `-16` missing asset, `-19` unsupported hardware).

---

## 2. Subsystem Layering

```
┌────────────────────────────────────────────────────────┐
│  Salivo Game / Graphics Code                           │
│  ><salivo.std.dxr::{RayDevice, AccelBlas, AccelTlas};  │
└───────────────────────────┬────────────────────────────┘
                            │
┌───────────────────────────▼────────────────────────────┐
│  Salivo Standard Library (std/dxr.sal)                 │
│  - RayDevice, AccelBlas, AccelTlas, RayPipeline        │
│  - Resource lifecycle management & Drop traits         │
└───────────────────────────┬────────────────────────────┘
                            │ (ABI shims: rtdxr*)
┌───────────────────────────▼────────────────────────────┐
│  C Runtime Engine (salivo_dxr_runtime.inc)             │
│  - ID3D12Device5 & ID3D12GraphicsCommandList4          │
│  - BVH builder, SBT layout, DispatchRays dispatcher    │
└───────────────────────────┬────────────────────────────┘
                            │
┌───────────────────────────▼────────────────────────────┐
│  Windows DirectX 12 Runtime (d3d12.dll, dxgi.dll)      │
│  - Hardware RT Cores (BVH Traversal & Intersection)    │
└────────────────────────────────────────────────────────┘
```

---

## 3. ABI Definition (`salivo_dxr_abi.def`)

The low-level C bridge functions registered into the compiler runtime:

```c
// Device & Swapchain
rtdxrdevicecreate(hwnd, width, height) -> int
rtdxrdevicedestroy(dev) -> int
rtdxrtiersupport(dev) -> int

// Acceleration Structures (BVH)
rtdxrblascreate(dev, vertexBuffer, vtxCount, stride, isOpaque) -> int
rtdxrblasdestroy(dev, blasHandle) -> int
rtdxrtlascreate(dev, instanceBufferGpuAddr, instanceCount) -> int
rtdxrtlasupdate(dev, tlasHandle, instanceBufferGpuAddr, instanceCount) -> int
rtdxrtlasdestroy(dev, tlasHandle) -> int

// Pipeline State & Shaders
rtdxrpipelinecreate(dev, dxilBytecodePtr, dxilBytecodeLen) -> int
rtdxrpipelinedestroy(dev, pipelineHandle) -> int

// Execution
rtdxrdispatchrays(dev, pipelineHandle, tlasHandle, sbtHandle, width, height) -> int
rtdxrpresent(dev, vsync) -> int
```

---

## 4. Phase-by-Phase Technical Implementation Plan

### Phase 1: D3D12 Device Initialization & Hardware Query

#### 1.1 Device Creation & Feature Check
Located in `crates/salivo_backend/src/salivo_dxr_runtime.inc`:
1. Initialize DXGI 1.6 factory (`CreateDXGIFactory2`).
2. Enumerate adapters to select the primary discrete GPU (`DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE`).
3. Create Direct3D 12 base device:
   ```c
   D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_1, &IID_ID3D12Device, (void**)&baseDevice);
   ```
4. Query `ID3D12Device5` for DXR support:
   ```c
   baseDevice->lpVtbl->QueryInterface(baseDevice, &IID_ID3D12Device5, (void**)&dxrDevice);
   
   D3D12_FEATURE_DATA_D3D12_OPTIONS5 opts = {0};
   dxrDevice->lpVtbl->CheckFeatureSupport(dxrDevice, D3D12_FEATURE_D3D12_OPTIONS5, &opts, sizeof(opts));
   if (opts.RaytracingTier == D3D12_RAYTRACING_TIER_NOT_SUPPORTED) {
       return -19; // Error: Hardware ray tracing unsupported
   }
   ```
5. Create command queue (`D3D12_COMMAND_LIST_TYPE_DIRECT`), command allocator, and direct command list 4 (`ID3D12GraphicsCommandList4`).
6. Create DXGI swap chain targeting the Win32 `HWND`.

---

### Phase 2: Acceleration Structures (GPU BVH Construction)

Ray tracing tests rays against geometric hierarchies (BVH) built directly into GPU memory.

#### 2.1 Bottom-Level Acceleration Structure (BLAS)
Represents raw mesh geometry:
* **Inputs:** Triangle vertex buffer (`DXGI_FORMAT_R32G32B32_FLOAT`), vertex count, stride.
* **Prebuild Info:** Query GPU memory requirements via `GetRaytracingAccelerationStructurePrebuildInfo`.
* **Allocations:** Allocate default GPU heap memory for the Result buffer and Scratch buffer.
* **Build:** Execute `cmdList->lpVtbl->BuildRaytracingAccelerationStructure(&desc, 0, NULL)`.
* **UAV Barrier:** Insert a resource barrier ensuring the BVH build completes before TLAS generation.

#### 2.2 Top-Level Acceleration Structure (TLAS)
Represents the scene containing instances placed in 3D world space:
* **Inputs:** Array of `D3D12_RAYTRACING_INSTANCE_DESC`:
  * `Transform`: 3x4 row-major affine transformation matrix.
  * `InstanceID`: User-accessible identifier for hit queries.
  * `InstanceMask`: 8-bit mask for selective ray inclusion (e.g. shadow rays vs camera rays).
  * `AccelerationStructure`: GPU virtual address of the target BLAS.
* **Dynamic Updates:** Support in-place rebuild / refit for dynamic moving objects each frame (`D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE`).

---

### Phase 3: Ray Tracing Pipeline State Object (RTPSO)

Unlike rasterization (Vertex + Pixel Shader), DXR uses a **State Object** composed of subobjects:

1. **DXIL Shader Libraries:**
   * **Ray Generation Shader (`[shader("raygeneration")]`):** Dispatches rays through each pixel.
   * **Miss Shader (`[shader("miss")]`):** Returns sky/ambient color when a ray hits nothing.
   * **Closest Hit Shader (`[shader("closesthit")]`):** Evaluates material shading, reflections, and shadow rays upon triangle hit.
   * **Any Hit Shader (`[shader("anyhit")]`):** Evaluates alpha-cutout / transparent textures.
2. **Hit Groups:** Couples the Closest Hit, Any Hit, and Intersection shaders.
3. **Shader Config:** Defines max payload size (e.g. 32 bytes for radiance + hit distance + depth) and attribute size (8 bytes for barycentrics).
4. **Global Root Signature:** Binds the TLAS (`t0`), Output UAV Texture (`u0`), and Constant Buffers (`b0`).

---

### Phase 4: Shader Binding Table (SBT)

The Shader Binding Table is a GPU buffer laid out with 64-byte aligned Shader Record identifiers:

```
┌──────────────────────────────────────────────────────────┐
│ RayGen Shader Record (64 bytes)                          │
│ [ RayGen Identifier | Local Root Arguments ]             │
├──────────────────────────────────────────────────────────┤
│ Miss Shader Records (64 bytes each)                      │
│ [ Miss (Radiance) Ident ]                                │
│ [ Miss (Shadow) Ident ]                                  │
├──────────────────────────────────────────────────────────┤
│ Hit Group Records (64 bytes each)                        │
│ [ HitGroup (Opaque Cube) Ident | Material Constant Data ]│
│ [ HitGroup (Mirror) Ident      | Reflectivity Data ]     │
└──────────────────────────────────────────────────────────┘
```

The runtime populates this buffer using `ID3D12StateObjectProperties::GetShaderIdentifier`.

---

### Phase 5: Ray Dispatch & Frame Present

Every frame in the game loop executes:

```c
D3D12_DISPATCH_RAYS_DESC dispatch = {0};
dispatch.RayGenerationShaderRecord.StartAddress = sbtGpuAddr + rayGenOffset;
dispatch.RayGenerationShaderRecord.SizeInBytes   = 64;
dispatch.MissShaderTable.StartAddress           = sbtGpuAddr + missOffset;
dispatch.MissShaderTable.SizeInBytes             = missCount * 64;
dispatch.MissShaderTable.StrideInBytes           = 64;
dispatch.HitGroupTable.StartAddress              = sbtGpuAddr + hitGroupOffset;
dispatch.HitGroupTable.SizeInBytes               = hitGroupCount * 64;
dispatch.HitGroupTable.StrideInBytes             = 64;
dispatch.Width                                  = windowWidth;
dispatch.Height                                 = windowHeight;
dispatch.Depth                                  = 1;

cmdList->lpVtbl->SetPipelineState1(cmdList, rtpso);
cmdList->lpVtbl->DispatchRays(cmdList, &dispatch);

// Transition output texture to COPY_SOURCE and copy to SwapChain backbuffer
// Present swapchain with VSync
```

---

## 5. Salivo Standard Library API (`std/dxr.sal`)

### 5.1 Type Definitions
```salivo
module salivo.std.dxr;

pub struct RayDevice {
    handle: int,
    width: int,
    height: int,
}

pub struct AccelBlas {
    handle: int,
    vertexCount: int,
}

pub struct AccelTlas {
    handle: int,
    instanceCount: int,
}

pub struct RayPipeline {
    handle: int,
}

pub struct RayInstance {
    blas: AccelBlas,
    posX: float,
    posY: float,
    posZ: float,
    rotX: float,
    rotY: float,
    rotZ: float,
    scaleX: float,
    scaleY: float,
    scaleZ: float,
}

pub enum DxrError {
    NotSupported,
    DeviceLost,
    InvalidShader,
    OutOfGpuMemory,
}
```

### 5.2 Deterministic Cleanup (RAII Drop)
```salivo
impl Drop for AccelBlas {
    func drop(self) {
        if (self.handle != 0) {
            rtdxrblasdestroy(self.handle);
        }
    }
}

impl Drop for AccelTlas {
    func drop(self) {
        if (self.handle != 0) {
            rtdxrtlasdestroy(self.handle);
        }
    }
}

impl Drop for RayPipeline {
    func drop(self) {
        if (self.handle != 0) {
            rtdxrpipelinedestroy(self.handle);
        }
    }
}
```

---

## 6. End-to-End Code Demonstration

### Salivo Application (`examples/game/game_raytracing.sal`)
```salivo
module game.raytracing;

><salivo.std.desktop::{windowCreate, windowRunning, windowPresent};
><salivo.std.game::{meshCube};
><salivo.std.dxr::{
    dxrNew, blasBuild, tlasBuild, pipelineCreate, dispatchRays,
    RayInstance, vecNew, push
};

pub func main() -> int {
    let win = windowCreate("Salivo Hardware DXR Demo", 1920, 1080);
    let dev = dxrNew(win)?;

    // 1. Build hardware BVH for 3D meshes
    let cube = meshCube();
    let cubeBlas = blasBuild(dev, cube)?;

    // 2. Load and compile raytracing pipeline
    let pipeline = pipelineCreate(dev, "shaders/raytrace.dxil")?;

    // 3. Setup scene instances (TLAS)
    let mut instances = vecNew<RayInstance>();
    instances = push<RayInstance>(instances, RayInstance {
        blas: cubeBlas,
        posX: 0.0, posY: 0.0, posZ: 4.0,
        rotX: 0.0, rotY: 45.0, rotZ: 0.0,
        scaleX: 1.0, scaleY: 1.0, scaleZ: 1.0
    });
    let tlas = tlasBuild(dev, instances)?;

    // 4. Real-time Ray Tracing Game Loop
    while (windowRunning(win)) {
        // Dispatches rays across 1920x1080 pixels via GPU RT cores
        dispatchRays(dev, pipeline, tlas, 1920, 1080);
        windowPresent(win);
    }
    return 0;
}
```

### Direct3D HLSL Ray Tracing Shader (`shaders/raytrace.hlsl`)
```hlsl
RaytracingAccelerationStructure SceneBVH : register(t0);
RWTexture2D<float4> OutputTarget : register(u0);

struct RayPayload {
    float3 radiance;
    uint bounce;
};

[shader("raygeneration")]
void RayGenShader() {
    uint2 pixel = DispatchRaysIndex().xy;
    float2 dims = DispatchRaysDimensions().xy;
    float2 uv = (pixel + 0.5f) / dims * 2.0f - 1.0f;
    uv.y = -uv.y;

    RayDesc ray;
    ray.Origin = float3(0.0f, 0.0f, 0.0f);
    ray.Direction = normalize(float3(uv.x * (dims.x / dims.y), uv.y, 1.0f));
    ray.TMin = 0.001f;
    ray.TMax = 10000.0f;

    RayPayload payload = { float3(0.0f, 0.0f, 0.0f), 0 };
    TraceRay(SceneBVH, RAY_FLAG_NONE, 0xFF, 0, 1, 0, ray, payload);

    OutputTarget[pixel] = float4(payload.radiance, 1.0f);
}

[shader("miss")]
void MissShader(inout RayPayload payload) {
    // Gradient Skybox
    payload.radiance = float3(0.2f, 0.4f, 0.8f);
}

[shader("closesthit")]
void ClosestHitShader(inout RayPayload payload, in BuiltInTriangleIntersectionAttributes attr) {
    // Shaded Gold Surface with Ambient Occlusion
    float3 normal = float3(0.0f, 1.0f, 0.0f);
    float3 lightDir = normalize(float3(0.5f, 1.0f, -0.5f));
    float diff = max(dot(normal, lightDir), 0.1f);
    
    payload.radiance = float3(1.0f, 0.84f, 0.0f) * diff;
}
```

---

## 7. Verification Gates & Test Protocol (`tests/stage38_4/`)

Verification script: `python scripts/stage38_4.py`

| Gate ID | Verification Condition |
| :--- | :--- |
| **G38.4.1** | `dxrNew` initializes Direct3D 12 and queries hardware Tier $\ge$ 1.0 on supported GPUs. |
| **G38.4.2** | `dxrNew` returns `DxrError::NotSupported` (-19) gracefully on non-RTX/Intel UHD hardware. |
| **G38.4.3** | `blasBuild` constructs valid GPU BVH buffers without driver validation errors. |
| **G38.4.4** | `tlasBuild` builds hierarchical instances and allows per-frame transformation updates. |
| **G38.4.5** | `pipelineCreate` compiles RTPSO state objects with RayGen, Miss, and Hit groups. |
| **G38.4.6** | `dispatchRays` successfully computes ray-triangle intersections and writes UAV pixels. |
| **G38.4.7** | Zero GPU/CPU memory leaks across 1,000 mesh and pipeline create/destroy cycles (`live_alloc_delta == 0`). |
| **G38.4.8** | Standalone executable size remains below 50 KB without external runtime dependencies. |
