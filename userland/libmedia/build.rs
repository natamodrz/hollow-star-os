//! Calculates tables for AAC, because programs have no floating point numbers.

use std::f64::consts::PI;
use std::fmt::Write;

fn table(out: &mut String, name: &str, kind: &str, values: impl Iterator<Item = f64>) {
    let values: Vec<String> = values.map(|v| format!("{}", v.round() as i64)).collect();
    let len = values.len();
    writeln!(
        out,
        "pub static {name}: [{kind}; {len}] = [{}];",
        values.join(",")
    )
    .unwrap();
}

/// First half of a Kaiser-Bessel window.
fn kaiser(len: usize, alpha: f64) -> Vec<f64> {
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..60 {
            term *= (x / 2.0 / f64::from(k)).powi(2);
            sum += term;
        }
        sum
    };
    let weight = |n: usize| {
        let x = 2.0 * n as f64 / len as f64 - 1.0;
        bessel(PI * alpha * (1.0 - x * x).max(0.0).sqrt())
    };
    let total: f64 = (0..=len).map(weight).sum();
    let mut sum = 0.0;
    (0..len)
        .map(|n| {
            sum += weight(n);
            (sum / total).sqrt()
        })
        .collect()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let one = f64::from(1 << 30);
    let mut out = String::new();
    // Powers of 4/3 in 1/8192.
    let powers = (0..8192).map(|q| f64::from(q).powf(4.0 / 3.0) * 8192.0);
    table(&mut out, "POWERS", "u32", powers);
    let roots = (0..4).map(|i| (f64::from(i) / 4.0).exp2() * one);
    table(&mut out, "ROOTS", "u32", roots);
    for (name, len, alpha) in [("LONG", 1024, 4.0), ("SHORT", 128, 6.0)] {
        let sine = (0..len).map(|n| ((n as f64 + 0.5) * PI / (2 * len) as f64).sin() * one);
        table(&mut out, &format!("SINE_{name}"), "i32", sine);
        let kaiser = kaiser(len, alpha).into_iter().map(|v| v * one);
        table(&mut out, &format!("KAISER_{name}"), "i32", kaiser);
        let angle = move |n: usize| (8 * n + 1) as f64 * PI / (8 * len) as f64;
        let turns = (0..len / 2).flat_map(|n| [angle(n).cos() * one, angle(n).sin() * one]);
        table(&mut out, &format!("TURNS_{name}"), "i32", turns);
    }
    let angle = |n: i32| f64::from(n) * PI / 256.0;
    let circle = (0..256).flat_map(|n| [angle(n).cos() * one, angle(n).sin() * one]);
    table(&mut out, "CIRCLE", "i32", circle);
    // Reflection coefficients of 3 and 4 bits, from the lowest one on.
    for bits in [3, 4] {
        let half = 1 << (bits - 1);
        let values = (-half..half).map(|c| {
            let steps = f64::from(half) + if c < 0 { 0.5 } else { -0.5 };
            (f64::from(c) * PI / 2.0 / steps).sin() * one
        });
        table(&mut out, &format!("REFLECTIONS_{bits}"), "i32", values);
    }

    // MP3 Layer III fixed-point tables (Q30 = 1 << 30):
    // 1. 36-point IMDCT cosine matrix: cos(pi/72 * (2*i + 1 + 18) * (2*k + 1)) for i=0..36, k=0..18
    let imdct36 = (0..36).flat_map(|i| {
        (0..18)
            .map(move |k| ((PI / 72.0) * f64::from(2 * i + 19) * f64::from(2 * k + 1)).cos() * one)
    });
    table(&mut out, "MP3_IMDCT36", "i32", imdct36);

    // 2. 12-point IMDCT cosine matrix: cos(pi/24 * (2*i + 1 + 6) * (2*k + 1)) for i=0..12, k=0..6
    let imdct12 = (0..12).flat_map(|i| {
        (0..6).map(move |k| ((PI / 24.0) * f64::from(2 * i + 7) * f64::from(2 * k + 1)).cos() * one)
    });
    table(&mut out, "MP3_IMDCT12", "i32", imdct12);

    // 3. IMDCT windows (normal, start, short, stop) in Q30
    let win_normal = (0..36).map(|i| (PI / 36.0 * (f64::from(i) + 0.5)).sin() * one);
    table(&mut out, "MP3_WIN_NORMAL", "i32", win_normal);
    let win_start = (0..36).map(|i| {
        let v = if i < 18 {
            (PI / 36.0 * (f64::from(i) + 0.5)).sin()
        } else if i < 24 {
            1.0
        } else if i < 30 {
            (PI / 12.0 * (f64::from(i - 18) + 0.5)).sin()
        } else {
            0.0
        };
        v * one
    });
    table(&mut out, "MP3_WIN_START", "i32", win_start);
    let win_short = (0..12).map(|i| (PI / 12.0 * (f64::from(i) + 0.5)).sin() * one);
    table(&mut out, "MP3_WIN_SHORT", "i32", win_short);
    let win_stop = (0..36).map(|i| {
        let v = if i < 6 {
            0.0
        } else if i < 12 {
            (PI / 12.0 * (f64::from(i - 6) + 0.5)).sin()
        } else if i < 18 {
            1.0
        } else {
            (PI / 36.0 * (f64::from(i) + 0.5)).sin()
        };
        v * one
    });
    table(&mut out, "MP3_WIN_STOP", "i32", win_stop);

    // 4. Anti-aliasing butterfly coefficients CS[8] and CA[8] in Q30
    const CI: [f64; 8] = [
        -0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037,
    ];
    table(
        &mut out,
        "MP3_CS",
        "i32",
        CI.iter().map(|&c| (1.0 / (1.0 + c * c).sqrt()) * one),
    );
    table(
        &mut out,
        "MP3_CA",
        "i32",
        CI.iter().map(|&c| (c / (1.0 + c * c).sqrt()) * one),
    );

    // 5. Polyphase synthesis filterbank cosine matrix N[64][32]: cos((16+i)*(2*k+1)*pi/64) in Q30
    let synth_cos = (0..64).flat_map(|i| {
        (0..32).map(move |k| (f64::from(16 + i) * f64::from(2 * k + 1) * PI / 64.0).cos() * one)
    });
    table(&mut out, "MP3_SYNTH_COS", "i32", synth_cos);

    // 6. Standard 512-tap Kaiser-sinc lowpass synthesis window (fc = 1/64, beta = 8.4) in Q30,
    // closely matching ISO 11172-3 D[512] with >85 dB stopband attenuation and alternating sign.
    let bessel_i0 = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..40 {
            term *= (x / (2.0 * f64::from(k))).powi(2);
            sum += term;
        }
        sum
    };
    let beta = 8.4_f64;
    let i0_beta = bessel_i0(beta);
    let synth_win = (0..512).map(|n| {
        let t = f64::from(n) - 256.0;
        let sinc = if t.abs() < 1e-9 {
            1.0
        } else {
            let x = PI * t / 32.0;
            x.sin() / x
        };
        let u = (f64::from(n) - 255.5) / 256.0;
        let w = bessel_i0(beta * (1.0 - u * u).max(0.0).sqrt()) / i0_beta;
        let sign = if (n / 64) % 2 == 1 { -1.0 } else { 1.0 };
        // Scale by 1/32 for polyphase normalization, converted to Q30.
        sign * sinc * w * 0.5 * one
    });
    table(&mut out, "MP3_SYNTH_WIN", "i32", synth_win);

    let path = std::env::var("OUT_DIR").unwrap() + "/tables.rs";
    std::fs::write(path, out).unwrap();
}
