//! Table of a laptop with a battery and a screen that can be made darker, for tests.

type Code = Vec<u8>;

/// Operation with a length.
fn list(op: &[u8], body: &[&[u8]]) -> Code {
    let body = body.concat();
    let length = body.len() + 2;
    assert!(length < 0x1000);
    let length = [0x40 | (length & 0xF) as u8, (length >> 4) as u8];
    [op, &length, &body].concat()
}

fn name(name: &[u8], value: &[u8]) -> Code {
    [&[8], name, value].concat()
}

fn number(number: u32) -> Code {
    [&[0x0C][..], &number.to_le_bytes()].concat()
}

/// `values`: charge, voltage and flags. Without them, an embedded controller has them.
pub fn table(values: Option<[u32; 3]>) -> Code {
    const DEVICE: &[u8] = &[0x5B, 0x82];
    const METHOD: &[u8] = &[0x14];
    const IF: &[u8] = &[0xA0];
    const RETURN: &[u8] = &[0xA4];
    let package = |values: &[u32]| {
        let entries = values.iter().flat_map(|value| number(*value));
        let entries: Code = entries.collect();
        list(&[0x12], &[&[values.len() as u8], &entries])
    };
    let state = match values {
        Some([charge, voltage, flags]) => [
            name(b"CAPL", &number(charge)),
            name(b"VOLT", &number(voltage)),
            name(b"FLAG", &number(flags)),
            // Two ports of the BIOS.
            b"\x5B\x80APMP\x01\x0A\xB2\x0A\x02".to_vec(),
            list(b"\x5B\x81", &[b"APMP\x01\x00\x08BRGT\x08"]),
        ]
        .concat(),
        None => [
            b"\x5B\x80ERAM\x03\x00\x0A\xFF".to_vec(),
            // 0x40 bytes are left out, then 16, 16, 8 and 8 bits follow.
            list(
                b"\x5B\x81",
                &[b"ERAM\x01\x00\x40\x20CAPL\x10VOLT\x10FLAG\x08BRGT\x08"],
            ),
        ]
        .concat(),
    };
    let ready = list(
        METHOD,
        &[b"_REG\x02", &list(IF, &[b"\x93\x68\x0A\x03\x70\x69ECON"])],
    );
    let here = list(IF, &[b"\x90ECON\x7BFLAG\x0A\x04\x00", RETURN, b"\x0A\x1F"]);
    // Changes a package and returns it, like most BIOSes do.
    let now = [
        &b"_BST\x00\x70\x7BFLAG\x0A\x02\x00\x88PBST\x00\x00"[..],
        b"\x70CAPL\x88PBST\x0A\x02\x00\x70VOLT\x88PBST\x0A\x03\x00",
        RETURN,
        b"PBST",
    ];
    let battery = list(
        DEVICE,
        &[
            b"BAT1",
            &name(b"_HID", &number(0x0A0C_D041)),
            &name(b"PBST", &package(&[0, u32::MAX, u32::MAX, u32::MAX])),
            &name(b"_BIF", &package(&[1, 4400, 4000, 1, 11_100])),
            &list(METHOD, &[b"_STA\x00", &here, RETURN, b"\x0A\x0F"]),
            &list(METHOD, &now),
        ],
    );
    let supply = list(
        DEVICE,
        &[
            b"ADP1",
            &name(b"_HID", b"\x0DACPI0003\x00"),
            &list(METHOD, &[b"_PSR\x00", RETURN, b"\x7BFLAG\x01\x00"]),
        ],
    );
    // The first two levels are for the mains and for the battery.
    let levels = package(&[80, 40, 0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
    // A ThinkPad looks for the level in the list first: from the third one on, the first that is as
    // high, and not lower than 0. Then it does something only if there is one.
    let set = [
        &b"_BCM\x01\x70\x89LVLS\x01\x68\x04\x00\x0A\x02\x60"[..],
        &list(IF, &[b"\x95\x60\x0A\x20\x70\x68BRGT"]),
    ];
    let screen = list(
        DEVICE,
        &[
            b"LCD_",
            &name(b"LVLS", &levels),
            &list(METHOD, &[b"_BCL\x00", RETURN, b"LVLS"]),
            &list(METHOD, &set),
            &list(METHOD, &[b"_BQC\x00", RETURN, b"BRGT"]),
        ],
    );
    let graphics = list(
        DEVICE,
        &[b"VGA_", &name(b"_ADR", &number(0x2_0000)), &screen],
    );
    // The keys for the brightness.
    let key = |event: &[u8], what: u8| {
        let place = b"\x86\\\x2F\x04_SB_EC0_VGA_LCD_\x0A";
        list(METHOD, &[event, b"\x00", place, &[what]])
    };
    let keys = [key(b"_Q11", 0x86), key(b"_Q12", 0x87)].concat();
    // Waits for an answer of the BIOS that never comes, as a ThinkPad does.
    let wait = list(&[0xA2], &[b"WAIT\x5B\x22\x01"]);
    let start = list(METHOD, &[b"_INI\x00", &wait]);
    let controller = list(
        DEVICE,
        &[
            b"EC0_",
            &name(b"_HID", &number(0x090C_D041)),
            &name(b"ECON", &[0]),
            &name(b"WAIT", &[1]),
            &start,
            &state,
            &ready,
            &battery,
            &supply,
            &graphics,
            &keys,
        ],
    );
    let code = list(&[0x10], &[b"\\_SB_", &controller]);

    let mut table = b"SSDT....\x02.TEST..TESTTEST........TEST....".to_vec();
    table.resize(36, 0);
    table.extend(code);
    let length = table.len() as u32;
    table[4..8].copy_from_slice(&length.to_le_bytes());
    table[9] = 0;
    let sum = table.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    table[9] = sum.wrapping_neg();
    table
}
