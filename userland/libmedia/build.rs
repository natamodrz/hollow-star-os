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
    let path = std::env::var("OUT_DIR").unwrap() + "/tables.rs";
    std::fs::write(path, out).unwrap();
}
