# External GPU Drivers (`.dkex`) & Control Panels

External GPU drivers (NVIDIA, Intel, AMD, VirtIO-GPU) live in separate repositories and are
installed as signed `.dkex` bundles under `/system/Library/Extensions/<Name>.dkex/` (optionally
packaged with a Control Panel `.hsapp` in a `.hspkg`).

## Architecture Overview

1. **Kernel hardware access (Stage 1, `v0.7.211`):**
   - `init` spawns the `.dkex` binary via `SpawnDriver` with its matched PCI device.
   - Use `libdelta::pci_bar_info`, `pci_map_bar` (`write_combining = true` for VRAM BARs via PAT),
     `pci_cfg_read` / `pci_cfg_write` (Command `0x04` and capabilities `>= 0x40`), `pci_enable_msi`
     (delivers `MSG_IRQ_NOTIFY` to your port on MSI vectors `16..24`), and `shm_pages` (pins DMA
     pages automatically).
   - Load firmware blobs from `/system/firmware/<vendor>/<name>` via `libdelta::firmware::load`.

2. **Display handoff, Telemetry & Control (Stage 2, `v0.7.212`):**
   - Register the service `SVC_GPU` (`"svc.gpu"`, allowed for user 0 / system drivers only).
   - Always answer `MSG_GPU_ADAPTER` (`0x910`, `GpuAdapterPacket`) with PCI IDs, VRAM MiB, driver
     and card name, and capability bits (`GPU_CAP_MODES | GPU_CAP_VSYNC | GPU_CAP_CURSOR |
     GPU_CAP_TELEMETRY | GPU_CAP_POWER | GPU_CAP_3D`).
   - `drv-fb` retains ownership of `svc.fb`. When `svc.gpu` advertises `GPU_CAP_VSYNC`, `drv-fb`
     attaches automatically and forwards `MSG_GPU_PRESENT` (`0x914`), `MSG_GPU_SET_MODE` (`0x913`),
     and `MSG_GPU_CURSOR` (`0x915`). If `svc.gpu` fails or disconnects, `drv-fb` falls back to
     built-in VBE/GOP/Intel output without losing the desktop.
   - Answer `MSG_GPU_TELEMETRY` (`0x911`, `GpuTelemetryPacket`) for `Tasks` (GPU graph, VRAM,
     temperature, clocks, fan) and Control Panel apps.
   - Answer `MSG_GPU_CONTROL` (`0x916`, `GpuControlPacket`) for power profiles, fan targets, VSync
     override, and clock offsets. **Enforce `libdelta::process_user(msg.sender_pid as usize) == Ok(0)`**
     so only administrator/Guardian-elevated tools can modify hardware settings.

3. **3D & Compute Acceleration (Stage 3, `v0.7.213`):**
   - Advertise `GPU_CAP_3D` in `GpuAdapterPacket::caps`.
   - **Automatic GLES1 / GLES2 / OpenCL / Linux OpenGL acceleration:** `libdelta::host3d::Host3d::open`
     automatically connects to `svc.gpu` first (before falling back to `svc.host` or CPU) and sends
     `MSG_GPU_CTX_CREATE` (`0x917`, `flags = GPU_CTX_HOST3D`) with a shared-memory `delta_abi::host_3d`
     command ring (`shm_id`). Set `READY = 1` and `FEATURES` in the ring header, process incoming
     `host_3d` commands, and clean up resources on `MSG_GPU_CTX_DESTROY` (`0x918`).
   - **Raw command buffers & fences (Vulkan / Mesa Gallium):** handle `MSG_GPU_CTX_CREATE`
     (`GPU_CTX_RAW_3D` / `GPU_CTX_COMPUTE`), `MSG_GPU_BO` (`0x91B`), `MSG_GPU_SUBMIT` (`0x919`),
     and `MSG_GPU_WAIT_FENCE` (`0x91A`).

## Licensing Reminder
- `userland/delta-abi` and `userland/libdelta` are **LGPL-2.1-or-later**.
- Never copy GPL-2.0-only Linux kernel driver code into GPL-3.0-or-later Hollow Star OS crates;
  prefer MIT/BSD-licensed drivers (e.g. NVIDIA Open GPU Kernel Modules, BSD DRM/KMS) or clean-room
  implementations.
