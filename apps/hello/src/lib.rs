#![cfg_attr(not(test), no_std)]

//! Demo `.hsapp` application bundle scaffold (`Hello.hsapp`).

use libdelta::SVC_DESKTOP;

pub const TARGET_COMPOSITOR_SERVICE: &str = SVC_DESKTOP;
pub const APP_BUNDLE_NAME: &str = "Hello.hsapp";
pub const APP_REQUIRED_ENTRIES: &[&str] = &["Assets/", "exec", "icon.png"];
