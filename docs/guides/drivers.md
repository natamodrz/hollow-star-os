# Writing and porting drivers

Drivers of Hollow Star OS are ordinary programs in Ring 3. The kernel only finds the hardware,
grants a driver its I/O ports, registers and interrupt, and starts it. A driver that crashes does
not take the system with it.

## For people

### 1. The path of a device

```text
hal/board-pc (finds it: PCI, ACPI, fixed ports)  ->  hal-core Device { kind, ports, memory, irq }
kernel/src/main.rs (start("... driver", PROGRAM, priority, devices))
kernel grants: I/O ports in the TSS bitmap, registers mapped on request, the IRQ, DMA pages
drivers/drv-<name> (Ring 3)  ->  service_register("svc.<name>") ->  programs call it by messages
```

The rule of `AGENTS.md`: the kernel never knows PC addresses. Ports, PCI IDs and MMIO addresses
belong in `hal/board-pc`; the kernel and the driver get them from a `Device`.

### 2. The smallest driver: `drivers/drv-rtc`

The battery-powered clock has two I/O ports, `0x70` and `0x71`.

1. **Finding it:** `hal/board-pc/src/lib.rs`, `fn clock()`, returns
   `Device { kind: DeviceKind::Clock, ports: [PortRange::new(0x70, 2), ...] }`.
2. **Starting it:** `kernel/src/main.rs` embeds the program
   (`static DRV_RTC = include_bytes!(env!("PROGRAM_DRV_RTC"))`, built by `kernel/build.rs`) and calls
   `start("clock driver", DRV_RTC, Priority::URGENT, clock)`. The kernel opens these ports for this
   program only.
3. **Serving:** the driver creates a port, registers `svc.clock` and answers each message:

```rust
let port = port_create(8)?;
service_register(SVC_CLOCK, port)?;
loop {
    let msg = port_recv(port)?;
    let reply = pack_msg(MSG_CLOCK_ACK, &time()?);
    let _ = port_reply(&msg, &reply);
}
```

   Only programs of the system (user `0`) may register a name that starts with `svc.`. A driver that
   can show or change private things checks who asks: `drv-ps2` and `drv-fb` answer a caller only if
   `libdelta::process_user(msg.sender_pid as usize)` is `Ok(0)`.

4. **Using the hardware:** `in`/`out` instructions in an `unsafe` block with a `// SAFETY:` comment
   (the kernel granted these ports to this program).

### 3. Devices with registers in memory, DMA and interrupts

`drivers/drv-net` (Intel, Realtek, Atheros) shows the whole set:

| Need | Call | Notes |
|------|------|-------|
| Registers (MMIO) | `net_controller(0)` (also `sound_controller`, `usb_controller`, `disk_controller`) | The kernel maps the BAR from the `Device` and returns `virt_base`, the kind and the IRQ. |
| DMA memory | `dma_page()` | A zeroed page with its physical address for the device. Never freed. |
| Interrupts | `irq_bind(port, irq)`, then `MSG_IRQ_NOTIFY` arrives on the port; `irq_ack(irq)` allows the next | Or poll with `port_recv_timeout` like `drv-net` does. |
| Firmware tables | `firmware_table(i)`, `map_firmware(phys, bytes)` | ACPI, BIOS data; used by `drv-power`. |

To support a new PCI card of a known kind, add its vendor and device ID to the matching function
in `hal/board-pc/src/pci.rs` (for example `network_controllers`). For a new kind of device:

1. Add a `DeviceKind` in `hal/hal-core/src/board.rs`.
2. Find it in `hal/board-pc` (usually `pci.rs`), with ports, memory and IRQ.
3. Teach the kernel which kinds use memory and DMA: `kernel/src/syscall.rs` (`fn controller`) and
   `kernel/src/proc/mod.rs` (`allocate_dma`), and add a kind constant like `NET_RTL8169` to
   `userland/delta-abi` if programs must tell kinds apart (Standard only; keep the numbers of the
   Deck edition).
4. Write `drivers/drv-<name>` (copy `drv-rtc`'s `Cargo.toml` and `build.rs`), add it to the
   workspace, to the first build list in `delta.sh` and to `kernel/build.rs`, embed and start it in
   `kernel/src/main.rs`.

### 3b. Drivers from disk, outside this repository (no kernel changes)

Since 0.7.35 a driver for a **PCI device without a built-in driver** does not need any change in
`kernel/`, `hal/` or `delta.sh`. It is an ordinary program in a bundle:

```text
/system/Library/Extensions/<Name>.dkex/
├── Info       name=<Name>, description=..., match=<vendor>:<product> or match=class:<cc><ss>
├── exec       the driver (x86 or x86_64)
└── Signature  who made these two files (tools/sign.py)
```

1. While the kernel starts, `hal/board-pc` lists the PCI devices that no built-in driver uses
   (`DeviceKind::Pci`): first memory BAR (at most 64 MiB), first two port BARs, IRQ.
2. After the file server, `init` (`userland/init/src/drivers.rs`) reads the bundles, and for each
   free device that a `match=` line names calls `spawn_driver` (`SyscallId::SpawnDriver = 102`,
   only `init` may). The kernel switches the device on (memory, ports, bus master, interrupts) and
   starts the driver with it at priority `URGENT`.
3. The driver calls `libdelta::pci_device()`: kind `PCI_DEVICE`, `virt_base` = its registers,
   mapped, and `irq_num`. `dma_page()`, `irq_bind()` and port I/O work as for built-in drivers.
   `libdelta::pci_devices()` (`SyscallId::PciDevices = 101`) lists the devices with their owners.
4. Drivers are packed as `.hspkg` with files below `/system/Library/Extensions/`. The Packages
   program warns that a driver gets the hardware and asks a second time; the driver starts with
   the next restart.

**Signatures.** A driver can reach all memory through its device, so only drivers with a known signature
start; the kernel log says why one was refused (`[init]   <Name>.dkex: refused, ...`, also with the
command `log` of the kernel console). On a computer with the private key of Hollow Star OS,
`tools/hspkg.py pack` signs the driver and the package by itself. Everybody else uses a key of their own:

```bash
python3 tools/sign.py keygen "Ann"
```

This makes `~/.hollow-star/signing.key` (never copy, print or commit it) and prints the public key.
Packages made afterwards are signed with it. On the computer that shall start the driver, once:

```bash
sudo guard trust <public key> Ann
```

```bash
sudo guard developer on
```

There is no way to start a driver without a signature, also not in developer mode. For a test with
QEMU, a bundle that is not in a package gets its file with `python3 tools/sign.py driver <Name>.dkex`.

Drivers live in their own repository, `~/project/hollow-star-drivers`, organized by device type,
vendor and product:

```text
hollow-star-drivers/
├── catalog.txt                         # PCI/USB ID -> package name & GitHub Release URL
├── tools/                              # build & Ed25519 sign scripts
└── <device>/<vendor>/<product>/        # e.g. gpu/nvidia/<product>, wifi/intel/<product>, modem/...
    ├── src/                            # driver source (built against HOLLOW_STAR_OS)
    ├── LICENCE                         # driver license (MIT / BSD / GPL-3.0)
    └── manifest / firmware metadata    # match= PCI/USB IDs; optional pinned firmware URL + SHA-256 + LICENCE.*
```

- **Git holds source code and metadata only** (no compiled binaries and no large vendor firmware blobs
  in Git history).
- **GitHub Releases** of `hollow-star-drivers` hold the compiled, Ed25519-signed `.hspkg` and `.dkex`
  artifacts (with any redistributable `/system/firmware/<vendor>/<name>` blobs and vendor `LICENCE.*`
  bundled into the `.hspkg` at build time).
- Only core boot/bring-up drivers (disks, screen, input, USB, sound, basic Ethernet) stay in
  `drivers/` in `hollow-star-os`.

### 4. Porting from Linux

Linux drivers teach how the hardware behaves: the order of register writes, the quirks of chip
revisions. But most of them are GPL-2.0 only, which cannot be mixed with GPL-3.0. So:

- Read the hardware documentation first (Intel and AMD datasheets, OSDev wiki, the specification of
  the bus: AHCI, xHCI, HD Audio, Intel 8254x...).
- Use the Linux driver only to understand behavior, then write the code yourself, in the style of
  this project. Do not copy functions, tables or comments.
- Code under MIT, BSD or GPL-2.0-or-later (some BSD drivers, many firmware headers) may be used with
  its notice.

### 5. Testing

1. **QEMU:** `./delta.sh smoke` starts both architectures. QEMU emulates many devices
   (`-device e1000`, `rtl8139`, `intel-hda`, `AC97`, `qemu-xhci`, `ich9-ahci`); the smoke command
   line in `delta.sh` (look for `-device`) shows how they are added. Add your device there while you
   work, and print a line from the driver
   (`println!("[name]   ...")`) that the smoke test can wait for.
2. **Logs:** `target/qemu-smoke-*.log` has the serial log, also a `CPU exception` with the address
   if the driver crashed.
3. **Real computer:** `./delta.sh usb` makes a stick image; the System program shows the hardware
   and the kernel log. Only test on copies of disks, never on disks with data.

## For AI agents

**Goal:** support device `<X>` with a Ring-3 driver, or add IDs of a new card to an existing driver.

0. **First choice for a new PCI device:** a driver from disk in `~/project/hollow-star-drivers`
   (section 3b), copied from `drv-edu`. It needs no change in this repository. Write it here only
   if the user asks, or if the system cannot start without it.

1. Read `AGENTS.md`, this file and the files named below. Never modify sibling repositories.
2. Decide the case:
   - **Same kind, new IDs:** only `hal/board-pc/src/pci.rs`. Done after step 6.
   - **New kind:** follow section 3 "For a new kind of device" exactly, in that order.
3. Files you may change: `hal/hal-core/src/board.rs`, `hal/board-pc/src/*.rs`,
   `kernel/src/main.rs`, `kernel/src/syscall.rs`, `kernel/src/proc/mod.rs`, `kernel/build.rs`,
   `userland/delta-abi/src/lib.rs` (only additions, Standard-only values documented as such),
   `drivers/drv-<name>/`, `delta.sh`, `Cargo.toml`.
4. Rules:
   - No PC addresses or PCI IDs in `kernel/`.
   - Every `unsafe` block (port I/O, volatile MMIO) has `// SAFETY:`.
   - Wait for the device with timeouts; a missing or broken device must not hang the start.
   - The driver must handle a missing device: return an error, do not panic.
   - GPL-2.0-only code must not be copied (see section 4).
5. Test in QEMU with the emulated device if QEMU has one; add a smoke marker if the device is part
   of the smoke command line.
6. Update `docs/architecture.md` (one entry), `folder_structure.txt` (new driver), raise `PATCH`,
   `cargo fmt --all`, then `tools/agent-check.sh --full`.

**Forbidden:** making, reading or copying private keys without being asked (`tools/sign.py keygen`,
`~/.hollow-star/`), `./delta.sh run`, testing on real disks, committing ACPI tables or firmware blobs
from the user's computer.

**Done when:** `./delta.sh ci` passes, the driver prints that it found the device in QEMU (or the
user confirms it on the real computer), and the system still starts without the device.
