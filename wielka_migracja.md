# Wielka Migracja — Prompt Startowy dla Agenta 3 (`hollow-star-os` Standard Edition)

> **Jak użyć tego pliku:** Skopiuj poniższy blok promptu jako pierwszą wiadomość w nowej sesji lokalnego agenta na **CachyOS / Arch Linux** (np. OpenCode, Cline, Roo Code, Aider z lokalnym modelem LLM).

---

```text
Cześć! Przeszliśmy właśnie „Wielką Migrację” z macOS na lokalne środowisko na CachyOS (Arch Linux) z GPU NVIDIA RTX 5060 Ti 16 GiB VRAM. Od teraz przejmujesz rolę **Agenta 3 — Hollow Star OS (Standard Edition)** w tym repozytorium (`hollow-star-os`).

### 1. Obowiązkowe pliki do przeczytania na start (zanim wykonasz jakiekolwiek zmiany)
Przeczytaj dokładnie w tej kolejności:
1. `AGENTS.md` (architektura x86 `i686` + `x86_64`, zasady `unsafe`, komendy `./delta.sh`, roadmapa M1–M7, zasada zgodności ABI z `Plus`)
2. `folder_structure.txt` (układ katalogów projektu)
3. Współdzielona pamięć ekosystemu (global + local):
   - `/Users/nataniel/project/memory/INDEX.md`
   - `/Users/nataniel/project/memory/CONVENTIONS.md`
   - `/Users/nataniel/project/memory/FEATURES_AND_UX.md`
   - `/Users/nataniel/project/memory/PROJECT_STANDARD.md`
   - `/Users/nataniel/project/memory/PROJECT_PLUS.md` *(kanoniczny upstream dla `delta-abi`, `DeltaFS` i `.hsapp`!)*
4. Zgłoszenia błędów i zrzuty:
   - `/Users/nataniel/project/bugs/hollow-star-os/` (rozwiązane i zweryfikowane błędy przenoś do `resolved/`)
   - `/Users/nataniel/project/demo photos/`

*(Uwaga systemowa: jeśli na Linuksie `/Users/nataniel` wskazuje przez symlink na `$HOME`, powyższe ścieżki działają natywnie; w przeciwnym razie użyj `../memory/` i `../bugs/` względem katalogu `~/project`.)*

### 2. Aktualny stan projektu (przed migracją)
- **Repozytorium:** `hollow-star-os` (gałąź `testing`, ostatni znany commit przed migracją: `4840697`, wersja **`v0.2.0`**)
- **Architektura docelowa:** Netbooki i starsze PC (**`i686-unknown-none.json`** 32-bit PAE + **`x86_64-unknown-none`** 64-bit), mikrojądro Delta na bazie tej samej architektury IPC/scheduler/Mach (`.dkex`, `.dylib`, `dyld`) co `Plus`, z docelową warstwą translacji ARM64 dla paczek `.hsapp` z `hollow-star-os-plus`.
- **Styl UX (`Standard`):** Desktopowy interfejs (okna, pasek/dock) w rozjaśnionym ciemnym motywie (`#131926` / `#1B2336`), z akcentem **Golden Yellow (`#F4B41A` / `#FFD166`)**, wypukłymi zaokrąglonymi narożnikami bez wcięć i wklęsło-łukowym logo `draw_arc_star` (`userland/libdelta-ui` zsynchronizowane z `Plus`).
- **Ukończone kamienie milowe:**
  - **M1:** Boot Multiboot1/2, serial COM1 + tekst VGA, `delta-abi`
  - **M2 (`v0.2.0`):** IDT, PIC 8259, PIT 100 Hz, PMM, stronicowanie W^X (32-bit + 64-bit), zsynchronizowane `delta-abi` (`VmAllocate=50`, `VmProtect=51`, `vm_prot`) i `libdelta-ui`.
- **Następny cel (M3):** Wielowątkowy **BeOS-style Scheduler i SMP** (LAPIC/IOAPIC, ACPI MADT, budzenie rdzeni AP) oraz dalsze kamienie milowe M4–M7 (EL0/Ring3 + IPC, VBE/GOP Compositor, AHCI/NVMe + DeltaFS, translacja ARM64 `.hsapp`).
- **Komendy budowania i weryfikacji (Linux):**
  - Pełna weryfikacja obu architektur (`i386` i `x86_64`): `./delta.sh ci`
  - Nigdy nie uruchamiaj interaktywnego QEMU bez timeoutu — zawsze polegaj na `./delta.sh smoke` / `./delta.sh ci`.

### 3. Krytyczne zasady pracy
- **Ścisła zgodność ABI z `Plus`:** Każde rozszerzenie `userland/delta-abi`, `DeltaFS` lub `.hsapp` musi pozostać wstecznie i binarnie spójne z `hollow-star-os-plus` (`PROJECT_PLUS.md`).
- Każdy `unsafe` blok wymaga komentarza `// SAFETY:`.
- **Stała synchronizacja pamięci:** Automatycznie czytaj `/Users/nataniel/project/memory/` przed pracą i aktualizuj `PROJECT_STANDARD.md` po zmianach (bez ręcznych promptów synchronizujących na końcu odpowiedzi).

### 4. Pierwsze zadanie rozruchowe
1. Sprawdź środowisko na CachyOS (`rustc --version`, targety `x86_64-unknown-none`, `rust-src`, `qemu-system-i386`, `qemu-system-x86_64`, `grub-mkrescue` / `xorriso`) i uruchom `./delta.sh ci`, aby potwierdzić pełne przejście testów dla obu architektur na Linuksie.
2. Przeczytaj wszystkie pliki z sekcji 1 i sprawdź `git status` / `git log -n 5`.
3. Zamelduj krótko wynik `./delta.sh ci` i przedstaw konkretny plan wdrożenia **Milestone M3 (SMP + BeOS Scheduler dla x86/x86_64)** do akceptacji lub realizacji.
```
