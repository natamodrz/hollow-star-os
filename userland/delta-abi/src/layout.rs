//! Compile-time check that every wire packet has the same layout on `i686`, `x86_64` and the
//! AArch64 build of Hollow Star OS+ (reference values: Deck `f5efc10`).
//!
//! `i686` aligns `u64` to 4 bytes, so a packet can silently lose its tail padding there and be
//! rejected by `unpack_msg` in a translated ARM64 app. Such structs need `repr(C, align(8))`.
//! Structs with `usize` fields (`*MmioInfo`, `DmaPageInfo`) are native-only and not listed.

use core::mem::{offset_of, size_of};

macro_rules! assert_layout {
    ($($ty:path, $size:literal { $($field:ident $off:literal),* })*) => {
        $(const _: () = {
            assert!(size_of::<$ty>() == $size);
            $(assert!(offset_of!($ty, $field) == $off);)*
        };)*
    };
}

assert_layout! {
    crate::IpcMessage, 128 {
        tag 0, sender_pid 8, reply_port 16, len 24, flags 28, data 32
    }
    crate::SysCaps, 64 {
        ram_total_bytes 0, ram_free_bytes 8, uptime_ms 16, cpu_count 24, has_wifi 25,
        has_bluetooth 26, board_name_len 27, board_name 28
    }
    crate::KbdPacket, 4 {
        kind 0, ch 1, _pad 2
    }
    crate::KbdDiagPacket, 84 {
        line 0, count 1, len 2, flags 3, text 4
    }
    crate::SdPartEntry, 12 {
        start_lba 0, sectors 4, part_type 8, role 9, _pad 10
    }
    crate::SdLayoutPacket, 64 {
        card_sectors 0, card_flags 8, status 12, parts 16
    }
    crate::PointerPacket, 8 {
        x 0, y 2, wheel 4, buttons 5, flags 6, _pad 7
    }
    crate::DesktopPacket, 96 {
        shm_id 0, arg 8, width 16, height 20, key_kind 24, key_ch 25, text_len 26, reserved
        27, status 28, text 32
    }
    crate::FbPacket, 48 {
        shm_id 0, width 8, height 12, pitch 16, bpp 20, shm_bytes 24, soc_temp_mc 28,
        brightness 32, hw_active 33, _pad 34, status 36, dirty 40
    }
    crate::AudioPacket, 40 {
        shm_id 0, frames_mixed 8, sample_count 16, freq_hz 20, duration_ms 22, volume 24,
        route 25, playing 26, jack_plugged 27, rt_priority 28, _pad 29, status 32
    }
    crate::VfsPartitionStat, 48 {
        total_bytes 0, free_bytes 8, mount_len 16, fs_len 17, writable 18, expandable 19,
        mount 20, fs_type 36
    }
    crate::SdIoPacket, 24 {
        lba 0, shm_id 8, count 16, status 20
    }
    crate::VfsPacket, 96 {
        shm_id 0, offset 8, size 16, path_len 20, is_dir 22, flags 23, status 24, path 28
    }
    crate::gpu::GpuInfoPacket, 52 {
        present 0, tech_version 1, revision 2, slices 3, qpus_per_slice 4, tmus_per_slice 5,
        semaphores 6, hdr 7, vpm_kib 8, clock_mhz 10, renderer 12, fill_status 13,
        pipeline_status 14, blit_status 15, fill_us 16, cpu_fill_us 20, gpu_mem_kib 24,
        blend_status 28, fault_test 29, fault_stage 30, _pad 31, fault 32
    }
    crate::gpu::GpuLayer, 16 {
        shm_id 0, x 4, y 6, w 8, h 10, opacity 12, flags 13, _pad 14
    }
    crate::gpu::GpuComposePacket, 80 {
        width 0, height 2, dirty 4, brightness 12, count 13, status 14, layers 16
    }
    crate::gpu::GpuAdapterPacket, 80 {
        vendor_id 0, device_id 2, vram_mib 4, caps 8, driver_len 12, name_len 13, _pad 14,
        driver 16, name 32
    }
    crate::gpu::GpuTelemetryPacket, 32 {
        gpu_busy_permille 0, temp_c 2, vram_used_mib 4, vram_total_mib 8, core_mhz 12,
        mem_mhz 14, fan_rpm 16, fan_percent 18, power_profile 19, power_mw 20, flags 24, status 28
    }
    crate::gpu::GpuDisplayMode, 8 {
        width 0, height 2, refresh_hz 4, flags 6
    }
    crate::gpu::GpuModeListPacket, 76 {
        start 0, total 2, count 4, _pad 5, status 8, modes 12
    }
    crate::gpu::GpuModePacket, 20 {
        width 0, height 4, refresh_hz 8, flags 10, pitch 12, status 16
    }
    crate::gpu::GpuPresentPacket, 28 {
        shm_id 0, width 4, height 6, dirty 8, flags 16, shift 20, status 24
    }
    crate::gpu::GpuCursorPacket, 20 {
        op 0, visible 1, hotspot_x 2, hotspot_y 3, shm_id 4, x 8, y 12, status 16
    }
    crate::gpu::GpuControlPacket, 16 {
        mask 0, power_profile 4, fan_percent 5, vsync_override 6, _pad 7, core_offset_mhz 8,
        mem_offset_mhz 10, status 12
    }
    crate::gpu::GpuContextPacket, 20 {
        ctx_id 0, shm_id 4, flags 8, features 12, status 16
    }
    crate::gpu::GpuSubmitPacket, 32 {
        ctx_id 0, cmd_shm_id 4, cmd_offset 8, cmd_bytes 12, target_shm_id 16, flags 20,
        fence_id 24, status 28
    }
    crate::gpu::GpuFencePacket, 16 {
        ctx_id 0, fence_id 4, timeout_ms 8, status 12
    }
    crate::gpu::GpuBoPacket, 24 {
        op 0, usage 1, _pad 2, ctx_id 4, handle 8, shm_id 12, size 16, status 20
    }
    crate::power::PowerStatusPacket, 8 {
        present 0, gauge 1, percent 2, flags 3, millivolts 4, i2c_addr 6, _pad 7
    }
    crate::power::BatteryEntry, 8 {
        present 0, percent 1, flags 2, _pad 3, millivolts 4, _pad2 6
    }
    crate::power::PowerBatteriesPacket, 36 {
        count 0, external 1, _pad 2, entries 4
    }
}
