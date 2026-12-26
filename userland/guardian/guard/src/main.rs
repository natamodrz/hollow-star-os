#![no_std]
#![no_main]

//! `guard`: shows what Guardian trusts and what the firewall lets through. Changing it needs the
//! rights of the system, so `sudo guard ...`, with which Guardian asks in its window. Settings does
//! the same.

use guardian_core::Buffer;
use guardian_core::command::Command;
use guardian_core::firewall::{self, RULES, RULES_MAX, Rule, Rules};
use guardian_core::signed::{self, FOLDER, OWN_KEYS, Own};
use libdelta::delta_abi::{IpcMessage, MSG_NET_RULE, SVC_NET, errno};
use libdelta::{Shm, fs, port_call, println, service_lookup, start_info};
use libdelta_ui::i18n::tr;

const FAILED: usize = 1;

const HELP: &str = "\
guard                                 shows everything
guard firewall allow|ask|block        for programs without a rule
guard firewall allow|block <program>  a rule for a name in `guard` or Settings
guard firewall forget <program>       takes the rule away
guard developer on|off                whether the keys below count
guard trust <public key> <name>       trusts files signed with this key
guard forget <public key>             does so no longer
Changes need sudo. A signature is needed by drivers, packages that change the
system, and updates. tools/sign.py in the sources makes keys and signatures.";
const HELP_PL: &str = "\
guard                                 pokazuje wszystko
guard firewall allow|ask|block        programy bez reguły: wpuść, pytaj, blokuj
guard firewall allow|block <program>  reguła dla nazwy z `guard` i Ustawień
guard firewall forget <program>       usuwa regułę
guard developer on|off                czy liczą się klucze poniżej
guard trust <klucz publiczny> <nazwa> ufa plikom podpisanym tym kluczem
guard forget <klucz publiczny>        już im nie ufa
Zmiany wymagają sudo. Podpisu potrzebują sterowniki, paczki zmieniające
system i aktualizacje. Klucze i podpisy tworzy tools/sign.py ze źródeł.";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    libdelta_ui::settings::load();
    let Some(own) = Command::read(start_info()) else {
        return usage();
    };
    let mut words = own.rest();
    let words = [(); 4].map(|()| words.next().unwrap_or(""));
    let changed = match words {
        ["", ..] => {
            show();
            return 0;
        }
        ["firewall", word, "", ""] => match Rule::parse(word) {
            Some(rule) => rules(|rules, out| rules.with_new(rule, out)),
            None => return usage(),
        },
        ["firewall", word @ ("allow" | "block" | "forget"), app, ""] if firewall::is_app(app) => {
            let may = match word {
                "allow" => Some(true),
                "block" => Some(false),
                _ => None,
            };
            rules(|rules, out| rules.with(app, may, out))
        }
        ["developer", "on", "", ""] => keys(|own, out| own.with_developer(true, out)),
        ["developer", "off", "", ""] => keys(|own, out| own.with_developer(false, out)),
        ["trust", key, name, ""] if signed::is_key(key) && signed::is_name(name) => {
            keys(|own, out| own.with(key, Some(name), out))
        }
        ["forget", key, "", ""] if signed::is_key(key) => keys(|own, out| own.with(key, None, out)),
        _ => return usage(),
    };
    match changed {
        Ok(()) => {
            println!("{}", tr("Done.", "Gotowe."));
            0
        }
        Err(errno::EACCES | errno::EPERM) => {
            println!("guard: {}", tr("this needs sudo", "to wymaga sudo"));
            FAILED
        }
        Err(code) => {
            println!("guard: {} {code}", tr("error", "błąd"));
            FAILED
        }
    }
}

fn usage() -> usize {
    println!("{}", tr(HELP, HELP_PL));
    FAILED
}

fn text_of(file: &libdelta::Result<Shm>) -> &str {
    let text = file.as_deref().unwrap_or(&[]);
    core::str::from_utf8(text).unwrap_or("")
}

fn show() {
    let file = fs::read(RULES);
    let rules = Rules(text_of(&file));
    let what = |rule| match rule {
        Rule::Allow => tr("allowed", "wpuszczane"),
        Rule::Ask => tr("ask", "pytaj"),
        Rule::Block => tr("blocked", "blokowane"),
    };
    println!(
        "{}: {}",
        tr("Network for new programs", "Sieć dla nowych programów"),
        what(rules.new_ones())
    );
    for (app, _) in rules.all() {
        println!("  {app}: {}", what(rules.of(app)));
    }
    let file = fs::read(OWN_KEYS);
    let own = Own(text_of(&file));
    let state = match own.developer() {
        true => tr("on", "włączony"),
        false => tr("off", "wyłączony"),
    };
    println!("{}: {state}", tr("Developer mode", "Tryb deweloperski"));
    for (key, name) in own.keys() {
        println!("  {name}: {key}");
    }
}

type Text = Buffer<RULES_MAX>;

fn rules(change: impl Fn(Rules, &mut Text) -> core::fmt::Result) -> libdelta::Result<()> {
    write(RULES, |old, out| change(Rules(old), out))?;
    // Without a network card there is nobody to tell.
    let _ = service_lookup(SVC_NET).and_then(|net| port_call(net, &IpcMessage::new(MSG_NET_RULE)));
    Ok(())
}

fn keys(change: impl Fn(Own, &mut Text) -> core::fmt::Result) -> libdelta::Result<()> {
    write(OWN_KEYS, |old, out| change(Own(old), out))
}

fn write(
    path: &str,
    change: impl Fn(&str, &mut Text) -> core::fmt::Result,
) -> libdelta::Result<()> {
    let old = match fs::read(path) {
        Err(errno::ENOENT) => Err(errno::ENOENT),
        // Rather no change than one that loses the others.
        Err(code) => return Err(code),
        old => old,
    };
    let mut new = Text::default();
    change(text_of(&old), &mut new).map_err(|_| errno::ENOMEM)?;
    let _ = fs::make_dir(FOLDER);
    fs::write(path, new.as_bytes())
}
