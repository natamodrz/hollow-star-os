# Planowane funkcje (`TBA`) — Hollow Star OS (Standard, PC i netbooki)

Plan funkcji po kamieniach milowych z [MILESTONES.md](MILESTONES.md). Dokument powstał z `hollow-star-os-deck/docs/features_tba.md` i zachowuje tę samą numerację, więc `TBA-5` oznacza tu to samo co w Decku. Etapy od `TBA-14` są na razie tylko w tej edycji. Treść jest dostosowana do komputerów `x86` i `x86_64`.

> Zasady bez zmian: żadnych adresów sprzętu w `kernel/`, sterowniki w Ring 3, zgodność z kanonicznym `delta-abi` i przechodzące `./delta.sh ci` na obu architekturach. Wersje według `MAJOR.MILESTONE.PATCH`: druga liczba to ostatni ukończony kamień milowy, a każda poprawka i nowa funkcja podnosi `PATCH`.
>
> Jeśli etapu nie da się skończyć za jednym razem, brakującą część dopisujemy tutaj.

## Najważniejsze różnice względem Decka

| Temat | Deck (Raspberry Pi) | Standard (PC) |
| :--- | :--- | :--- |
| Aplikacje | Jedna na pełnym ekranie | Wiele okien naraz, pasek zadań, `Alt+Tab` |
| Aplikacje w tle | Zamrażane jak w iOS | Działają dalej; na dysk trafia tylko nieużywana pamięć |
| Wejście | USB przez DWC2 | Wbudowana klawiatura i touchpad PS/2, USB przez UHCI/OHCI/xHCI |
| Grafika | VideoCore IV (`drv-v3d`) | VBE/GOP i CPU, potem Intel GMA |
| Dysk | Karta SD rośnie przy pierwszym starcie | Instalator na dysk HDD/SSD, także obok innego systemu |
| Zasilanie | Układy UPS na I2C | Bateria, pokrywa i uśpienie przez ACPI |

## Przegląd

| Etap | Nazwa | Wymaga | Cel | Stan |
| :--- | :--- | :--- | :--- | :--- |
| **TBA-0** | Klawiatura, touchpad i mysz | M6 | Wejście działa na prawdziwym netbooku bez podłączania czegokolwiek | 🟡 Częściowo |
| **TBA-1** | Boot logo, rozdzielczość i pulpit z oknami | M6 | Pulpit PC z Topbarem, Dockiem, oknem Start i wieloma oknami | 🟡 Częściowo |
| **TBA-1.5** | Instalator na dysk | M5, M6 | Instalacja z pendrive'a, CD lub DVD na HDD i SSD bez uszkodzenia istniejących partycji | 🟡 Częściowo |
| **TBA-2** | DWM i grafika GPU | TBA-1 | Płynna kompozycja okien, na początku na CPU, potem na Intel GMA | 🟡 Częściowo |
| **TBA-3** | Framework Neutron | TBA-1 | Wspólne kontrolki i style podobne do CSS | ✅ Gotowe (0.7.96: `userland/libneutron` + `apps/calculator` w oknie o zmiennym rozmiarze) |
| **TBA-4** | Użytkownicy i ekran logowania | M5, M6 | Konta, hasła i oddzielne katalogi domowe | 🟡 Etap 1 + konta + nowy ekran logowania + uprawnienia + blokada `Win+L` i przełączanie kont (0.7.58–0.7.100) |
| **TBA-5** | Sandbox aplikacji | M4, TBA-4 | Aplikacja ma dostęp tylko do tego, co zadeklarowała | ⬜ Nierozpoczęty |
| **TBA-6** | Pamięć wymiany i oszczędzanie energii | M5 | Dużo okien przy 256 MiB – 1 GiB RAM, uśpienie, stan baterii | 🟡 Częściowo |
| **TBA-7** | Portowanie z Linuksa, BusyBox i Bash, X11 i Wayland | M5, TBA-1 | Programy z kodu źródłowego, także okienkowe, jako `.hsapp` dla `x86` i `x86_64` | 🟡 W toku (POSIX + `fork`/`exec` + Bash/BusyBox + `mmap`/`socketpair` + 1:1 SMP `pthread` 0.7.100 + API C audio/okna/entropia 0.7.98 + 32-bit na `x86_64` 0.7.103; serwer Wayland 0.7.148, `libwayland` 0.7.150, X11 przez Xwayland 0.7.155, schowek, menu, kursory i paczki 0.7.156) |
| **TBA-8** | Receptury budowania | M5 | Jedno polecenie od źródeł do obrazu `.iso` | ⬜ Nierozpoczęty |
| **TBA-9** | Guardian | TBA-5 | Podpisy sterowników, firewall, skaner integralności i `sudo` z oknem na pulpicie | 🟡 Etapy 1 i 2: `sudo` z chronionym oknem, podpisy, firewall; brakuje skanera i TPM |
| **TBA-10** | SDK i zdalny debugger | Sieć | Wgrywanie i debugowanie aplikacji przez Ethernet | ⬜ Nierozpoczęty |
| **TBA-11** | Kod czytelny dla ludzi | — | Projekt da się utrzymać bez AI | 🟡 Częściowo |
| **TBA-12** | Aktualizacje OTA | TBA-9, sieć | Podpisane aktualizacje z powrotem do poprzedniej wersji | 🟡 Częściowo (0.7.99: strumieniowy updater z paskiem postępu, SHA-256, kopia `.old` i `system-<arch>.hspkg`; podpisy Ed25519 z TBA-9; brakuje auto-rollbacku) |
| **TBA-13** | Kompozycje systemu | TBA-1 | Motywy `.hstheme` zgodne z Deckiem | 🟡 Częściowo |
| **TBA-14** | Dokumentacja dla ludzi i agentów AI | M6; rozdziały o portowaniu: TBA-7 | Poradniki portowania sterowników oraz tworzenia i portowania aplikacji | ✅ Gotowe (poradniki w `docs/guides/` + osobne repozytorium `hollow-star-os-docs` EN/PL i `agentic/`) |
| **TBA-15** | Programy z Linuksa w oknach | TBA-1, TBA-6, TBA-7 | Gotowe programy z Linuksa na pulpicie Hollow Star OS | 🟡 W toku (0.7.168: `lin-compat` włącza zgodność w jądrze i instaluje systemy z archiwów, tylko `x86_64`) |
| **TBA-16** | Programy z macOS w oknach | TBA-15 | To samo dla macOS, tylko na `x86_64` | ⬜ Nierozpoczęty |
| **TBA-17** | Interaktywne widżety | TBA-1, TBA-3; udostępnianie: TBA-5 | Własne widżety na pulpicie, które reagują na kliknięcia | ⬜ Nierozpoczęty |
| **TBA-18** | Usługa instalatora `.hspkg` | M6; podpisy: TBA-9 | Instalowanie sterowników, a później kompozycji, dźwięków i aplikacji z jednej paczki | 🟡 Etap 2 gotowy + instalacja per-użytkownik bez admina (0.7.97) + aplikacje w Start (0.7.95) |
| **TBA-19** | Zwykłe komputery (amd64) | M6 | Standard działa też na stacjonarnych komputerach i laptopach | 🟡 Częściowo |
| **TBA-20** | Grafika wektorowa | M6 | Ikony i czcionki ostre w każdej wielkości | 🟡 Częściowo |
| **TBA-21** | Wi-Fi i sieć przewodowa | M6 | Ethernet z TCP/IP, potem Wi-Fi | 🟡 W toku |
| **TBA-22** | Szybsze programy ARM64 | M7 | Programy z Decka działają płynnie, także z rozmyciem | ⬜ Nierozpoczęty |
| **TBA-23** | Vulkan | TBA-2 | Programy i gry z Vulkanem działają na kartach, które go znają | 🟡 Częściowo |
| **TBA-24** | Sterowniki z paczek | TBA-18 | Sterowniki spoza projektu instaluje się jak programy, bez zmian w jądrze | 🟡 Częściowo |
| **TBA-25** | NVIDIA GeForce 9600 GT | TBA-24 | Obraz i przyspieszenie 2D na karcie 9600 GT 512 MB | ⬜ Później |

Stan sprawdzony 15 grudnia 2026 (wersja 0.7.105). Etapy **TBA-3** i **TBA-14** są gotowe; pozostałe są w toku lub czekają na testy na fizycznym sprzęcie.

---

## TBA-0 — Klawiatura, touchpad i mysz

**Stan:** 🟡 Częściowo. Klawiatura PS/2 i USB, mysz PS/2 i USB, kontrolery UHCI, OHCI, EHCI i xHCI działają. Touchpad Synaptics przewija dwoma palcami i przy krawędzi (`userland/libtouch`), ale nie był jeszcze sprawdzony na netbooku. Od 0.7.192 działają też Elantech (wersje 1–4) i starsze ALPS (jeden palec, przewijanie przy krawędzi), na razie sprawdzone tylko na symulowanych urządzeniach w testach. Od 0.7.195 działają też klikane ALPS z protokołem 7 (dwa palce), również tylko na symulacjach. ALPS z protokołami 3–6 i 8 działają jak mysz, bo nie ma do nich opisu na wolnej licencji. Zostało sprawdzenie na fizycznym netbooku. Klawisze multimedialne klawiatur USB (raport Consumer) działają od 0.7.194, także dla Odtwarzacza w tle; sprawdzone w QEMU na udawanej klawiaturze. Od 0.7.193 działa jasność ekranu przez ACPI (klawisze i ☀ na górnym pasku), sprawdzona tylko w QEMU; na laptopach, których BIOS zostawia jasność sterownikowi grafiki, zostają klawisze samego firmware'u.
- `drv-ps2`: kontroler i8042, klawiatura (także klawisze `Fn` zgłaszane jako zwykłe kody) i touchpad. Najpierw zwykły tryb myszy PS/2, potem protokoły Synaptics, ALPS i Elantech: przewijanie dwoma palcami i stuknięcie jako klik.
- **Od 0.7.52 (lista życzeń, punkt 7):** F1–F12 docierają do programów (`KeyCode::Function` dla F3–F12), Terminal wysyła je jako sekwencje VT (`ESC O P` … `ESC [24~`, opisane w `TERMCAP`), a klawisze głośności (PS/2 `E0 20/2E/30`, czyli F1–F3 ThinkPada, i USB) zmieniają głośność o 10% lub wyciszają. Jasność ekranu (ACPI) działa od 0.7.193, a klawisze multimedialne z osobnego raportu USB (Consumer) od 0.7.194.
- `drv-usb`: kontrolery UHCI, OHCI i EHCI znalezione na PCI, z obsługą podłączania w trakcie pracy. Raporty HID dekoduje `delta_abi::hid`, wspólne z Deckiem.
- Zdarzenia takie jak w Decku: `PointerPacket`, `PointerClick`, `PointerDrag`, `Scroll`, `Super`.
- Diagnostyka wejścia w Ustawieniach i na ekranie, gdy nie wykryto klawiatury. Netbooki nie mają portu szeregowego.
- **Gotowe, gdy:** na fizycznym netbooku działa wbudowana klawiatura i touchpad oraz mysz USB, a w QEMU przechodzą testy PS/2 i USB.

## TBA-1 — Boot logo, rozdzielczość i pulpit z oknami

**Stan:** 🟡 Częściowo. Gotowe: logo startowe z postępem, własna rozdzielczość matrycy netbooka, Topbar (z niezależnymi daemonami apletów od 0.7.94), Dock z przypinaniem, Start (z aplikacjami użytkownika od 0.7.95, kolejnością kafelków i siatką kolumn/wierszy w Ustawieniach od 0.7.104), powiadomienia systemowe (0.7.101), Game Mode z blokadą kursora i szybkim bezpośrednim blitem (0.7.97, 0.7.108), przyciąganie okien do krawędzi ekranu (snapping lewo/prawo/maksymalizacja w 0.7.108), wiele okien, `Alt+Tab`, chowanie Docka i muzyka w tle (WAV/M4A/MP3/Audio CD, naprawiony dekoder MP3 w 0.7.105). Brakuje wyboru rozdzielczości w Ustawieniach.
- **Boot logo** z paskiem postępu zamiast logów; logi pod klawiszem `Esc`.
- **Rozdzielczość:** natywny tryb matrycy (`1024×600`, `1280×800`, `1366×768`) wybierany przy starcie przez VBE lub GOP. Zmiana w Ustawieniach działa po restarcie, bo VBE i GOP są dostępne tylko podczas rozruchu. Zmiana na żywo wymaga sterownika karty graficznej (TBA-2).
- **Pulpit:** Topbar (po lewej `★` i menu aktywnej aplikacji, po prawej zegar, bateria i sieć), duży zegar z datą i okno Start.
- **Okna:** przesuwanie, zmiana rozmiaru, minimalizacja, maksymalizacja i przyciąganie do krawędzi. Dock pozostaje widoczny i pokazuje otwarte aplikacje. `Alt+Tab` przełącza okna.
- Na ekranach o wysokości 600 px maksymalizacja chowa Dock, żeby nie zabierał miejsca.
- Bateria, Wi-Fi i Bluetooth pojawiają się tylko po wykryciu sprzętu.
- **Gotowe, gdy:** trzy aplikacje działają w osobnych oknach, a muzyka gra w tle podczas przełączania.

## TBA-1.5 — Instalator na dysk

**Stan:** 🟡 Częściowo. Gotowe:
- obraz płyty `./delta.sh iso` (`tools/make_iso.py`: ISO 9660 z nazwami Rock Ridge, El Torito dla BIOS i UEFI 32/64-bit, 10 MiB), który startuje w QEMU na wszystkich czterech rodzajach firmware;
- rdzeń instalatora `fs/src/install.rs`: wolne miejsce albo cały dysk (MBR), GRUB w pierwszym MiB własnego obszaru, więc działa też za partycją Windows XP od sektora 63, podpis dysku i inne partycje zostają, a GRUB dostaje wpis „Other system”. Na kopii obrazu (`mkdisk --install`) w QEMU startuje Hollow Star z dysku (BIOS i UEFI) i drugi system.

- program `apps/install` (ikona „Install” na pulpicie systemu z pendrive'a, płyty lub sieci, EN/PL): lista dysków stałych (bez dysku w pamięci), wolne miejsce, ponowna instalacja w miejscu poprzedniego Hollow Star (od 0.7.17, razem z wolnym miejscem obok, więc `/user` rośnie; inne systemy zostają) albo cały dysk, podsumowanie z partycjami, które zostają, drugie potwierdzenie i postęp. Kopiuje `/system` i `/user` (ustawienia i język zostają; od 0.7.67 kreator pyta tylko o pierwsze konto), GRUB, jądro jednej architektury (`arch.cfg`) i pliki UEFI z `/system/install` dysku live. W QEMU (wersja 0.7.4): instalacja z płyty obok partycji FAT32 (64-bit) i na cały pusty dysk (32-bit), potem start z dysku przez BIOS i UEFI oraz start drugiego systemu z menu GRUB-a.

Napędy CD/DVD (ATAPI na IDE i AHCI) i odczyt ISO 9660 (Joliet, Rock Ridge) jako `/cd` są od 0.7.47. Brakuje wyboru konkretnej partycji, instalacji obok systemu na dysku GPT, SMART i sprawdzenia na prawdziwym komputerze. Od 0.7.73 działają też płyty Audio CD (utwory jako pliki WAV, od 0.7.74 z nazwami z CD-Text) i wysuwanie płyt oraz pendrive’ów przez przeciągnięcie do Kosza; prawdziwa płyta Audio CD czeka na test.
Odpowiednik automatycznego powiększania `/user` z Decka. Na PC system nie może sam zająć całego dysku, bo często jest tam Windows lub Linux.
- Start z pendrive'a, płyty CD lub DVD w trybie live, a instalacja jako osobna aplikacja.
- **Płyty CD i DVD:** obraz `.iso` (ISO 9660, El Torito) uruchamiany przez BIOS i UEFI, mieszczący się na płycie CD (700 MB). `drv-ata` obsługuje napędy IDE i SATA przez ATAPI. Po starcie system działa z pamięci, więc płytę można wyjąć.
- **Dyski talerzowe (HDD):** instalacja na dyskach IDE i SATA, także starych. Partycje wyrównane do 4 KiB, pliki systemu zapisane obok siebie, żeby głowica mniej się przesuwała, i sprawdzanie zapisanych danych z pomijaniem uszkodzonych miejsc. Stan dysku (SMART) jest pokazywany przed instalacją.
- Widok dysków i partycji (MBR i GPT). Do wyboru: wolne miejsce, wskazana partycja albo cały dysk.
- Przed zapisem podsumowanie z listą partycji, które zostaną usunięte, i osobne potwierdzenie.
- Rozruch BIOS i UEFI (`BOOTIA32.EFI`, `BOOTX64.EFI`) z zachowaniem wpisu istniejącego systemu.
- `/user` zajmuje całe wybrane miejsce (od 0.7.16, do 2 TiB w MBR).
- **Gotowe, gdy:** instalacja obok innego systemu w QEMU pozostawia tamten system sprawny, a instalacja z płyty na dysk talerzowy działa na prawdziwym komputerze.

## TBA-2 — DWM i grafika GPU

**Stan:** 🟡 Częściowo. Gotowe: kompozycja tylko zmienionych obszarów + szybki bezpośredni blit dla okien Game Mode (0.7.108), własna rozdzielczość matrycy GMA, podwójne buforowanie VSync i sprzętowy kursor 64×64 ARGB dla Intel HD (`libgma/src/cursor.rs`, `drv-fb` w 0.7.108, poprawka hotspotu w 0.7.110), blitter `XY_SRC_COPY_BLT`/`XY_COLOR_BLT`, żywy silnik 3D Intel HD Haswell `RCS0` (`0x02000`, `libgma/src/rcs.rs` + `libgma/src/gen75.rs` + `drv-fb/src/render.rs`, `FB_FLIP_3D` w 0.7.111) oraz OpenGL ES 1.0 (Rust `userland/libgl`) i OpenGL ES 1.1 (C/C++ `libGLESv1_CM.a` z FPU/SSE od 0.7.107). W planach na później: pełne wykonanie shaderów EU 3D dla OpenGL ES, `drv-gma` ze zmianą rozdzielczości na żywo, OpenCL (GPGPU na RCS0) i OpenAL (audio 3D nad `svc.audio`).
- **2.1 CPU:** kompozycja tylko zmienionych obszarów, animacje taktowane czasem (`libdelta_ui::anim` z Decka). SSE2 tam, gdzie procesor je ma.
- **2.2 Tryb graficzny:** własna rozdzielczość matrycy jest gotowa (`hal/board-pc/src/gma.rs`, działa na netbooku). Zostaje `drv-gma` dla Intel GMA 950 i 3150, czyli układów z większości netbooków. Zmiana rozdzielczości na żywo, VSync i sprzętowy kursor.
- **2.2b Intel HD (2.–4. generacja Core, np. ThinkPad L540):** etap 1 gotowy w 0.7.70: dwa obrazy przełączane w takt ekranu, bez rwania (`hal/board-pc/src/igfx.rs`, `userland/libgma/src/flip.rs`), działa na L540 (test 2026-12-12). Następne etapy: jasność ekranu, sprzętowy kursor, zmiana rozdzielczości i drugi ekran, potem 3D.
- **2.3 Akceleracja (na prośbę użytkownika):** blitter kopiuje gotowy obraz na ekran w takt odświeżania (`userland/libgma`, czeka na test na netbooku). Potem przesuwanie okien blitterem oraz mieszanie warstw i blur na potoku 3D.
- **2.4 Przeniesienie rysowania na GPU (prośba użytkownika z 12 grudnia 2026), etapy:** (1) 🟡 blitter Haswella kopiuje brakujące części obrazu + `XY_COLOR_BLT`/`XY_SRC_COPY_BLT` i sprzętowy kursor 64×64 ARGB (0.7.78, 0.7.108); (2) 🟡 fundamenty silnika 3D Haswell (`userland/libgma/src/rcs.rs`: pierścień `RCS0`, `PIPELINE_SELECT`, `STATE_BASE_ADDRESS`, `3DSTATE_DRAWING_RECTANGLE`, `3DPRIMITIVE`, `PIPE_CONTROL` z testami jednostkowymi w 0.7.109); (3) ⬜ shadery EU, tablice powierzchni i kompozycja/efekty 3D na RCS; (4) ⬜ OpenGL ES (`libGLESv1_CM`/`libgl`) na silniku 3D; (5) ⬜ OpenCL. Każdy etap ma test przy starcie i wraca do CPU, gdy układ nie działa.
- Każdy inny układ (Radeon, GeForce, VIA) działa przez VBE/GOP i CPU. Protokół `svc.gpu` jest wspólny z Deckiem.
- **Gotowe, gdy:** przesuwanie okna nie rwie obrazu na Atomie N270, a brak sterownika GPU nie blokuje pulpitu.

## TBA-3 — Framework Neutron

**Stan:** ✅ Gotowe (0.7.96).
- `userland/libneutron`: cykl życia aplikacji (`NeutronApp` z oknem o zmiennym rozmiarze), kontrolki (`Container`, `Label`, `Button`, `Toggle`, `Progress`, `ListItem`), okna dialogowe (`Dialog`) i menu w Topbarze.
- Arkusze stylów podobne do CSS (`StyleSheet::parse`: `flex`, `grid`, `grid-template-columns`, `padding`, `margin`, `gap`, `border-radius`, `transition`, zmienne motywu `var(--*)`).
- Układ reaguje na zmianę rozmiaru okna (`Tree::layout`), a API `#![no_std]` jest przenośne na ARM64, `x86` i `x86_64`.
- **Gotowe, gdy:** jedna aplikacja systemowa działa na Neutronie w oknie o zmiennym rozmiarze (`apps/calculator`, 0.7.96).

## TBA-4 — Użytkownicy i ekran logowania

**Stan:** 🟡 Etap 1 (0.7.58): konta w `/user/accounts` (hasło opcjonalne, SHA-256 z solą), folder konta `/user/<nazwa>` widoczny po zalogowaniu jako `/user`, ekran logowania z animacjami (`apps/login`), pierwsze konto w kreatorze, Wyloguj w menu ★, konta administratora i zwykłe (zwykłe nie uruchamiają Dysków, Aktualizacji i Pakietów). Brakuje: właścicieli plików na dysku, blokady po zamknięciu pokrywy.
- **Od 0.7.59:** Ustawienia → Konta: lista kont (obrazek z literą, nazwa, rodzaj, „bez hasła”), dodawanie (nazwa a-z0-9, administrator lub użytkownik, hasło dwa razy, może być puste), zmiana własnego hasła (ze starym hasłem), administrator ustawia hasło innym bez starego, zmienia rodzaj i usuwa konta (nie swoje, nie ostatniego administratora; folder trafia do jego Kosza `/user/trash/<nazwa>`). Zasady sprawdza `vfsd` (`MSG_VFS_ACCOUNT`, `vfs_core::accounts::apply`), nie program.
- **Od 0.7.63 (zastępuje wygląd z 0.7.60):** ekran logowania w stylu szklanych pulpitów z wczesnych lat 2000 (własny rysunek, bez cudzych obrazków): fioletowe zasłony i kołyszące się promienie światła nad jasnym horyzontem, na środku szklana ramka z białym panelem, nad nią gwiazda Hollow Star. W panelu lista kont (z paskiem przewijania), a wybrane konto powiększa się do obrazka, nazwy i pola hasła z okrągłym zielonym przyciskiem. Na ramce „Wyłącz >” (wyłącz albo uruchom ponownie, też F2) i „Anuluj” (powrót do listy, też Esc). Po złym haśle pole się trzęsie, po dobrym widać powitanie i ekran ciemnieje. Przy `effects=0` nic się nie rusza.
- **Od 0.7.64:** motyw Aurora (Ustawienia → Wygląd): tapeta z ekranu logowania, fioletowy akcent i okna, dock oraz menu ze szkła. Tapeta Aurora jest też osobno w Ustawienia → Tapeta. Po wybraniu konta na ekranie logowania pojawia się jego tapeta. Osobne dźwięki logowania i wylogowania (`logon`, `logoff`).
- **Od 0.7.65:** Aurora narysowana od nowa (ciemny fiolet, niebiesko-białe wstęgi światła po bokach, jasny poziomy pas nad lawendową podłogą) i nowa animacja logowania: gwiazda zjeżdża na środek ekranu, pod nią zmieniają się napisy stanu, potem zostaje sama tapeta i pojawia się pulpit.
- **Od 0.7.75:** motyw klasyczny ma własny ekran logowania (ciemna karta z gwiazdą i zegarem na tle migoczących gwiazd), a Aurora pięć kolorów, ruchome światło na pulpicie i ciemną wersję na noc według zegara. Tapetą może być własny plik JPG lub PNG (prawy przycisk → „Ustaw jako tapetę”).
- **Od 0.7.76:** ekran logowania zawsze ma motyw konta używanego ostatnio (także bez hasła) i nie ma fioletowych dodatków. Blokada i odblokowanie mają dźwięki wylogowania i logowania. Aurora ma dziesięć kolorów i drugą tapetę „Kurtyny”. Dźwięki freedesktop zastąpiły tony, a każdy dźwięk można osobno wyłączyć.
- **Od 0.7.77:** zdjęcie konta do wyboru (16 rysunków, 12 kolorów albo własny plik JPG/PNG), wylogowanie i wyłączanie mają wygląd ekranu logowania, a szklany kursor ma 9 kolorów.
- **Od 0.7.78:** nowy czarny ekran włączania z logo, krokiem i paskiem postępu; wyłączanie i wylogowanie w tym samym procesie co ekran logowania; Ustawienia → Ekran (przesunięcie obrazu); więcej kolumn i strona Informacje w Zadaniach; narzędzia w Dyskach (szybkość, powierzchnia, szczegóły, zajęte miejsce).
- **Od 0.7.79:** karty SD z własną ikoną (czytniki zgodne ze standardem sprawdzone w QEMU, Realtek RTS5227 z L540 czeka na test, exFAT jeszcze nie); Ustawienia → Zegar (położenie zegara na pulpicie); wspólne strony Dźwięki oraz Mysz i kursor; tapeta pulpitu na ekranie wyłączania.
- **Od 0.7.61:** kreator pierwszego uruchomienia ma stronę „Inne konta”: po pierwszym koncie (administrator) można dodać kolejne (nazwa, administrator lub użytkownik, hasło), Pomiń/Dalej.
- **Od 0.7.68:** menu ★ ma „Zablokuj” (też klawisz menu i L) i „Przełącz użytkownika”. Programy konta działają dalej, a po podaniu hasła wracają te same okna. Na jednym komputerze może być zalogowanych wiele kont naraz; okna, schowek i pliki jednego są niedostępne dla drugiego. Wyłączenie komputera wylogowuje wszystkich.
- **Od 0.7.67:** na systemie z pendrive'a, płyty lub sieci kreator pyta, czy wypróbować system (konto `demo` bez hasła), czy zainstalować go na dysku. Zainstalowany system pyta o własne pierwsze konto. Przed wyłączeniem i ponownym uruchomieniem konto jest wylogowywane (bez dźwięku wylogowania), a komputer czeka na koniec dźwięku wyłączania.
- **Od 0.7.62 (pilnowanie uprawnień, etap 1):** jądro trzyma numer użytkownika każdego procesu (0 = system; `fork` zachowuje, nowy program dostaje `child_user` rodzica; wywołania `ProcessUser = 111`, `SetChildUser = 112`, to drugie tylko dla systemu). `vfsd` daje każdemu zalogowaniu nowy numer (od 1000), pulpit ustawia go programom konta, a przy każdym żądaniu `vfsd` pyta jądro o numer nadawcy, zamiast wierzyć programowi. Zwykłe konto nie pisze do `/system`, nie czyta i nie pisze w folderach innych kont, nikt poza systemem nie zmienia `/user/accounts` bezpośrednio, formatowanie i wysuwanie dysków tylko dla administratora, tylko system loguje; programy konta, które się wylogowało, nie mogą nic. Konsola `star>` na porcie szeregowym, testy dymne i automatyczne działają jako system. Sprawdzone w QEMU x86 i x86_64 (Bash jako `jan` i `marek`).
- **Zostało (etap 2):** numery kont stałe między zalogowaniami (dziś nowy przy każdym zalogowaniu) i właściciel pliku zapisany na dysku (DeltaFS nie ma jeszcze właścicieli ani praw `rwx`); `gid` i grupy; usługi systemu (np. `svc.sounds`, instalator paczek) wykonują prośby programów jako system — każda usługa musi sama sprawdzać numer nadawcy; ~~zwykłe konta nadal czytają `/user/accounts`~~ (od 0.7.187 czyta je tylko system, programy mają `/proc/accounts` bez skrótów, skróty to Argon2id, a sektory dysków czyta tylko system); dopisanie do istniejącego pliku w zabronionym miejscu zgłasza błąd dopiero przy `close` (plik się nie zmienia); administrator nie może jeszcze „wejść” na inne konto (odpowiednik `sudo`/`su`); dyski inne niż `/system` i `/user` (pendrive, drugi dysk) są otwarte dla wszystkich kont; procesy z wylogowanego konta dalej działają (nie mają już praw do plików), pulpit powinien je kończyć; blokada po czasie i po zamknięciu pokrywy.
- Konto `root` i konta użytkowników z katalogami `/user/home/<nazwa>/`.
- Ekran logowania po boot logo oraz blokada po zamknięciu pokrywy i po wybudzeniu.
- **Gotowe, gdy:** zwykły użytkownik nie może pisać do `/system` ani do cudzego katalogu (✅ w QEMU od 0.7.62, czeka na test na sprzęcie).

## TBA-5 — Sandbox aplikacji

**Stan:** ⬜ Nierozpoczęty.
- Uprawnienia w `Info.plist` paczki `.hsapp`: pliki, dźwięk, sieć, USB, uruchamianie procesów.
- Sprawdzanie w jądrze i w `vfsd`, pytanie o zgodę w oknie dialogowym.
- Te same reguły obowiązują aplikacje ARM64 uruchamiane przez `compat-arm64`.
- **Gotowe, gdy:** aplikacja testowa nie odczyta plików innej aplikacji, także po tłumaczeniu z ARM64.

## TBA-6 — Pamięć wymiany i oszczędzanie energii

**Stan:** 🟡 Częściowo. Bateria działa na netbooku. Pamięć wymiany działa w QEMU od 0.7.158. Brakuje uśpienia i zmiany taktowania procesora.
W Decku aplikacje w tle są zamrażane. Na PC okna w tle mają działać dalej, więc oszczędzamy inaczej.
- **Pamięć wymiany:** przy braku RAM jądro zapisuje na dysk strony najdłużej nieużywane. Sterowniki, kompozytor i dźwięk zostają w RAM. **Działa w QEMU od 0.7.158:** plik `/user/.swap`, wielkość w `/user/config/swap` (MiB, `0` wyłącza), a bez tego tyle, ile RAM (128–512 MiB) na zainstalowanym systemie. Program 252 MiB działa przy 256 MiB RAM. Gdy i plik jest pełny, kończy się największy program. Polecenia `swap`, `swapon` i `swapoff` od 0.7.186, bez restartu. Brakuje: ustawienia w Ustawieniach, próby z dźwiękiem i testu na netbooku.
- Zminimalizowane okna dostają niższy priorytet, ale nie są zatrzymywane.
- **Mało pamięci (0.7.54, lista życzeń, punkt 35):** pulpit co 0,5 s sprawdza wolny RAM (`GetSysCaps`) i raz pokazuje ostrzeżenie, gdy zostaje mniej niż 5% lub 32 MiB; znów może ostrzec, gdy wolne wróci powyżej dwukrotności progu. Ekranu błędu jądra (panic) jeszcze nie ma: komunikat idzie tylko na port szeregowy.
- **Bateria (gotowe, działa na netbooku):** poziom i ładowanie z ACPI, zgłaszane przez `svc.power` tym samym pakietem co w Decku. Od 0.7.68 sterownik czyta wszystkie tablice ACPI (wcześniej 8) i nie zawiesza się na kodzie BIOS-u, który czeka bez końca; na ThinkPadzie L540 to nie wystarczyło: raport z 2026-12-12 pokazał, że dane baterii są w pamięci kontrolera pod `0xFE802000`, do której jądro nie wpuszczało sterownika. Poprawione w 0.7.69 (sprawdzone z kodem BIOS-u L540 na Macu, na laptopie jeszcze nie). Testy automatyczne zapisują stan baterii i kod BIOS-u (`acpi.aml`).
- **Uśpienie:** zamknięcie pokrywy usypia komputer (ACPI S3). Hibernacja w późniejszym etapie.
- **Przycisk zasilania (0.7.73):** blokuje ekran, wyłącza komputer albo nic nie robi (Ustawienia, Zasilanie); uśpienie później. Pełne wyłączanie netbooka (Aspire One) poprawione, czeka na test.
- **Procesor:** niższe taktowanie przy bezczynności (SpeedStep, PowerNow!) i kontrola temperatury.
- **Gotowe, gdy:** przy 256 MiB RAM można otworzyć więcej okien, niż mieści pamięć, a dźwięk się nie zacina.

## TBA-7 — Portowanie z Linuksa, BusyBox i Bash, X11 i Wayland

**Stan:** 🟡 W toku.
- **Etap 1 (0.7.27, gotowy):** `userland/libdelta-posix` — mała biblioteka C. `main(argc, argv)`, `printf` i rodzina (bez liczb zmiennoprzecinkowych), `FILE`, `malloc`, teksty, `qsort`, `open`/`read`/`write`/`lseek`/`close` (pliki czytane w całości, zapisywane przy zamknięciu), `unlink`, `mkdir`. `build_support::compile_c` kompiluje C clangiem (`-mgeneral-regs-only`). Przykład `apps/hello-c` → `/system/apps/HelloC.hsapp`, sprawdzany w teście smoke na `x86` i `x86_64`.
- **Etap 2 (0.7.28, gotowy):** argumenty i zmienne środowiska (`SpawnElfWith = 7`, strona `START_INFO` pod `0x7FFF_F000`), `run program argumenty` w powłoce, `posix_spawn`/`posix_spawnp` z `addopen`/`adddup2`/`addclose`, `waitpid` (także `-1` i `WNOHANG`), potoki przez serwer `svc.pipe` (`userland/pipes`), `dup`/`dup2`/`fcntl`/`FD_CLOEXEC`, folder bieżący i ścieżki względne, `stat`/`opendir`/`readdir`, `time`/`clock_gettime`/`strftime`/`sleep`, `signal`/`sigaction`/`raise`/`kill`, `termios` i `ioctl(TIOCGWINSZ)` jako zapamiętane ustawienia. `apps/posix-test` sprawdza to w teście smoke na `x86` i `x86_64`.
- **Zrobione w 0.7.31:** prawdziwe `fork` (kopia prywatnej pamięci) i `exec` (ten sam numer procesu) w jądrze oraz rodzina `exec*` w `libdelta-posix`.
- **Zrobione w 0.7.38:** BusyBox 1.37 jako port (`ports/busybox/build.sh <arch> --pack` → `BusyBox-<arch>.hspkg`, `/user/apps/busybox`): `ash` ze skryptami, potokami i funkcjami, coreutils, `grep`, `sed`, `find`. Bash jest następny.
- **Zrobione w 0.7.39:** GNU Bash 5.2.37 jako port (`ports/bash/build.sh <arch> --pack` → `Bash-<arch>.hspkg`, `/user/apps/bash`): tablice, tablice asocjacyjne, `[[ =~ ]]`, funkcje, podpowłoki, potoki między programami. Na razie bez readline, historii i kontroli zadań (czekają na tryb surowy terminala i sygnały między programami).
- **Zrobione w 0.7.41:** wybór powłoki w Ustawieniach (Terminal → Powłoka: `star>`, Bash, BusyBox ash). Terminal ma tryb surowy i edycję linii (`termios`), klawisze VT100 i rozmiar okna, więc Bash działa z readline, historią i Tab. `bash.bashrc` udostępnia polecenia BusyBox bez przedrostka `busybox`.
- **Zrobione w 0.7.42:** sygnały między programami (`kill`, `sigaction`, maski, `sigsuspend`, zatrzymanie i wznowienie), grupy procesów i kontrola zadań: Ctrl+C, Ctrl+Z i Ctrl+\\ w Terminalu, a w Bashu `jobs`, `fg`, `bg`, `&`, `kill %1`.
- **Zrobione w 0.7.45:** gniazda BSD, `poll` i `select`.
- **Zrobione w 0.7.49:** wpisywany tekst jest widoczny w Bashu i ash (bug 7): `fflush` naprawdę wypisuje, `poll`/`select` pytają terminal o wpisane klawisze, `O_NONBLOCK` na terminalu.
- **Zrobione w 0.7.50 (lista życzeń, punkt 2):** `alarm`, `ualarm`, `setitimer`/`getitimer` (`ITIMER_REAL`, co 10 ms) i `SIGALRM` z jądra; `sleep`, `usleep`, `nanosleep`, `poll` i `select` kończą się po obsłużonym sygnale (`EINTR`, pozostały czas), więc Ctrl+C przerywa `sleep` w ash, a `read -t` w Bashu działa. Terminal od razu wie o zmianie `ISIG` (`tcsetattr`), a znaki dla programu przerwanego sygnałem nie giną.
- **Zrobione w 0.7.55 (lista życzeń, punkty 4 i 33):** Bash i BusyBox są na każdym dysku systemu w `/system/bin` (ustawienia Basha w `/system/etc/bash.bashrc`), Terminal uruchamia zawsze Basha, a wybór powłoki zniknął z Ustawień. `star>` zostaje tylko na porcie szeregowym jako konsola awaryjna i do testów. Paczki `.hspkg` mogą instalować programy wiersza poleceń do `/system/bin` (i ich ustawienia do `/system/etc`); `PATH=/system/bin:/user/bin`.
- **Zrobione w 0.7.96–0.7.103:** `mmap`/`munmap`/`mprotect`/`msync`/`mlock`/`munlock` + `shm_open`/`shm_unlink` (`sys/mman.h`), dwukierunkowe `socketpair(AF_UNIX, ...)` (`Fd::Pair`), `ITIMER_VIRTUAL`/`ITIMER_PROF` (0.7.96); API C dla gier i portów (`<sys/random.h>`, `/dev/urandom`, `<delta/audio.h>`, `<delta/window.h>` w 0.7.98); **prawdziwa wielowątkowość jądra 1:1 SMP** (`ThreadCreate`/`Exit`/`Join`/`GetTid`/`Sleep` + `pthread.h` na wątkach jądra w 0.7.100) oraz **natywna zgodność aplikacji 32-bitowych `EM_386` na `x86_64`** (0.7.103) — wszystko sprawdzone w `apps/posix-test` i `Hello32.hsapp` na obu architekturach.
- **Brakuje jeszcze:** liczby zmiennoprzecinkowe w C (FPU w jądrze), serwer Wayland/Xwayland.
- **Etap 3:** Toybox lub BusyBox, potem Bash (pobranie źródeł za zgodą użytkownika).
- `libdelta-posix`: pliki, potoki, `malloc`, wątki i gniazda.
- BusyBox lub Toybox oraz Bash w Terminalu.
- Warstwa podobna do SDL dla prostych gier i programów graficznych w oknie.
- **Wayland:** serwer w Ring 3, który zamienia każde okno programu na zwykłe okno w `svc.desktop`, z naszym paskiem tytułu, dockiem i `Alt+Tab`. Obsługuje klawiaturę, mysz, schowek i zmianę rozmiaru. Na początku obraz rysuje procesor.
- **X11:** Xwayland działa jako klient tego serwera, dzięki czemu starsze programy też dostają osobne okna. Startuje dopiero, gdy jakiś program go potrzebuje.
- **Etapy Wayland i X11 (plan z 2026-12-24, gotowe wszystkie etapy):**
  1. **Gniazda uniksowe:** `socket(AF_UNIX)`, `bind`, `listen`, `accept`, `connect` i przekazywanie deskryptorów (`SCM_RIGHTS`), a `poll` naprawdę czeka na potoki i te gniazda. **Gotowe w 0.7.146** (`SOCK_STREAM`; od 0.7.148 końce programu zabitego przez system też się zamykają).
  2. **Pamięć i czekanie:** `memfd_create`, `shm_open` i `mmap(MAP_SHARED)` na prawdziwym `Shm` (także po `fork` i z powiększaniem zmapowanego bufora), `mremap`, `epoll`, `eventfd`, `timerfd`, 256 deskryptorów na program. **Gotowe w 0.7.147.** Mapa zwykłego pliku nadal jest kopią, którą zapisuje `msync`.
  3. **Serwer Wayland w Ring 3:** `wl_compositor`, `wl_shm`, `wl_seat`, `wl_output`, `xdg_wm_base`; jedno okno programu to jedno okno `svc.desktop`. Test: mały własny klient w C (`apps/wayland-test`). **Gotowe w 0.7.148** (`userland/wayland`; startuje, gdy jakiś program się łączy). Menu, schowek i kursory doszły w etapie 6.
  4. **Biblioteki i pierwszy program:** `libffi`, `libwayland`, `libxkbcommon` z układami klawiatury, `pixman`; potem SDL2 z Waylandem i jeden zwykły program z Linuksa. Wszystko linkowane statycznie, bo `dlopen` niczego nie ładuje. **Biblioteki i SDL2 gotowe w 0.7.150** (`ports/wayland`, `ports/sdl2/build.sh <arch> --wayland`). **Zwykły program z Linuksa: terminal `havoc` w 0.7.152** (`ports/havoc`), razem z pseudoterminalami (`forkpty`), które przydadzą się też `xterm`. **W 0.7.154:** `ncurses` i `htop` oraz `/proc` w układzie z Linuksa.
  5. **X11:** Xwayland bez okna głównego, `libxcb`, `libX11`; test: `xeyes` albo `xterm`. **Gotowe w 0.7.155** (`ports/x11`): Xwayland startuje, gdy jakiś program łączy się z `:0`, a serwer Wayland jest dla niego menedżerem okien. `xeyes` jest w systemie, `xterm` i `xclock` budują się obok (paczki od etapu 6).
  6. **Schowek, kursory, zmiana rozmiaru, wyskakujące menu, paczki `.hspkg`. Gotowe w 0.7.156:** jeden schowek tekstu dla pulpitu, Waylanda i X11 (oraz zaznaczenie „primary” między programami Wayland), menu obu rodzajów programów, wskaźniki programów, zmiana rozmiaru przez program i co całe znaki w `xterm`, paczki `XTerm`, `XClock` i `Havoc`, czcionka X11 z polskimi literami, czyszczenie `/tmp` przy pierwszym logowaniu. **W 0.7.157:** wygładzane czcionki w `xterm` (FreeType, fontconfig, Xft) i czcionka systemu jako TrueType.
  - **Etap 2 (0.7.208, gotowe):** przezroczyste okna i cienie wokół menu (`DESKTOP_ALPHA` z premultiplied ARGB8888, bez podwójnego prostokątnego cienia kompozytora dla okien bez ramki), minimalizowanie z programu (`MSG_DESKTOP_MINIMIZE`, `xdg_toplevel.set_minimized` i X11 `WM_CHANGE_STATE`), skala buforów (`wl_surface.set_buffer_scale` i `damage_buffer` ze skalowaniem powierzchni i kursorów), przeciąganie między programami Wayland (`wl_data_device.start_drag` z pełnym cyklem `enter`/`motion`/`accept`/`set_actions`/`drop`/`receive`/`finish`), obrazy w schowku (`image/png`, `image/bmp`, `image/jpeg` w Wayland i `image/png` w X11). `wl_subcompositor` jest od 0.7.190.
  - **Etap 3 (0.7.209, gotowe):** EGL dla okien Wayland (`EGL_PLATFORM_WAYLAND_KHR` przez `libwayland-client` + `wl_shm`) i wiele kontekstów EGL naraz (`lin-compat/libs/egl.c`), protokoły Wayland dla gier 3D (`zwp_relative_pointer_manager_v1`, `zwp_pointer_constraints_v1`, rola `DragIcon`), oraz obsługa zmiany rozmiaru okien w SDL2 (`SDL_WINDOW_RESIZABLE` + `DELTA_KEY_RESIZE` z realokacją `Shm` w `libdelta-posix` i aktualizacją bufora GLES1/GLES2) + `-O3` SSE2 dla `libGLESv1_CM`.
  - **Zostało na później:** natywny GLX w Xwayland, test na prawdziwym sprzęcie.
- Wymaga to w `libdelta-posix` gniazd lokalnych i przekazywania pamięci współdzielonej między programami.
- Biblioteki GTK, Qt i SDL korzystają potem z Waylanda lub X11 bez przepisywania programów.
- Kompilacja dla `i686` i `x86_64`. Paczka może zawierać obie wersje i wersję ARM64.
- Chodzi o kompilację ze źródeł. Gotowe pliki binarne z Linuksa to osobny etap, TBA-15.
- **Gotowe, gdy:** skrypt Bash z potokami działa w Terminalu, a po jednym programie dla Waylanda i X11 działa w osobnym oknie jako `.hsapp`.

## TBA-8 — Receptury budowania

**Stan:** ⬜ Nierozpoczęty. `./delta.sh` buduje już obrazy dla obu architektur, ale bez receptur dla aplikacji.
- Jedno polecenie na macOS i Linuksie buduje jądro, aplikacje i obrazy `.iso` dla obu architektur.
- Pliki `recipes/apps/*.toml` opisują źródło, łatki i pakowanie aplikacji.
- **Gotowe, gdy:** czysty system zbuduje obraz i dwie aplikacje z receptur.

## TBA-9 — Guardian

**Stan:** 🟡 Etapy 1 i 2 gotowe (opis w `docs/architecture.md`, „Guardian”): `svc.guardian`, `sudo` i chronione okno, podpisy, tryb deweloperski, firewall. Skaner i TPM później.
- ✅ **Podpisy Ed25519 (etap 2)** dla sterowników `.dkex`, paczek i aktualizacji. Klucze prywatne są na dwóch komputerach autora, nigdy w repozytorium ani na GitHubie. Sterownik bez podpisu nie startuje, a paczka bez podpisu, która zmienia system, wymaga zgody w oknie Guardiana. Biblioteki nie mają osobnych podpisów, bo system nie ładuje bibliotek z dysku; chronią je podpisy paczek i aktualizacji.
- ✅ **Tryb deweloperski (etap 2):** `sudo guard developer on` i `sudo guard trust <klucz> <nazwa>` albo Ustawienia → Guardian. Wtedy liczą się też własne klucze. Bez podpisu nadal nic nie startuje.
- ✅ **Firewall dla każdej aplikacji (etap 2):** wpuść, pytaj albo zablokuj; `sudo guard firewall ...` albo Ustawienia → Guardian. Domyślnie wszystko jest wpuszczane.
- Skaner plików z pendrive'ów i sumy kontrolne `/system`, z niskim priorytetem.
- **Sprzętowy TPM (nie wymagany, ale zalecany):** jeśli komputer ma TPM 1.2 lub 2.0, Guardian zapisuje w nim pomiary jądra i sterowników (PCR) i trzyma klucze, np. do szyfrowania `/user`. Bez TPM wszystko działa tak samo, tylko bez tej ochrony; Ustawienia pokazują, czy TPM jest używany.
- ✅ **`sudo` z oknem na pulpicie (życzenie z 2026-12-24, etap 1):** `sudo <polecenie>` w terminalu nie pyta o hasło w terminalu, tylko Guardian pokazuje okno na pulpicie. Okno mówi, który program prosi i jakie polecenie ma się wykonać.
  - Hasło wpisuje się tylko w tym oknie, więc terminal ani uruchomiony w nim program go nie widzą. Inne programy nie mogą tego okna zasłonić, kliknąć ani czytać z niego klawiszy.
  - Prosić mogą tylko konta administratorów. Zgoda dotyczy jednego polecenia i nie jest zapamiętywana.
  - Sposób potwierdzenia jest wymienny: najpierw hasło, potem **odcisk palca** (potrzebny sterownik czytnika), a hasło zostaje jako zapas. Ekran logowania i blokada już pytają Guardiana o hasło (`MSG_GUARDIAN_CONFIRM`), ze wspólnym limitem prób.
  - Bez pulpitu (konsola tekstowa i szeregowa, `star>`) `sudo` pyta zwyczajnie w konsoli: `Password: `, a wpisywanych znaków nie widać.
- **Gotowe, gdy:** zmieniony `.dkex` nie zostanie załadowany, a `sudo` w terminalu wykona polecenie dopiero po haśle w oknie na pulpicie.

## TBA-10 — SDK i zdalny debugger

**Stan:** ⬜ Nierozpoczęty.
- `delta-sdk` z szablonami aplikacji i pakowaniem `.hsapp`.
- Wgrywanie, uruchamianie i logi przez Ethernet z komputera z macOS lub Linuksem.
- Dostęp tylko po zalogowaniu hasłem administratora. Domyślnie wyłączony.
- Podgląd procesów, wątków na każdym rdzeniu, pamięci i dysku. Ten sam program obsługuje Decka.
- **Gotowe, gdy:** połączenie bez hasła jest odrzucane, a z hasłem można uruchomić aplikację i zobaczyć jej logi.

## TBA-11 — Kod czytelny dla ludzi

**Stan:** 🟡 Częściowo. Trwa przy każdej zmianie: krótkie moduły i komentarze. Brakuje mapy kodu i listy kroków debugowania.
- Krótkie moduły, nazwane stałe, komentarze wyjaśniające nietypowe zachowanie sprzętu.
- Mapa kodu od rozruchu do pulpitu i lista kroków debugowania.
- **Gotowe, gdy:** nowa osoba prześledzi start systemu na podstawie samej dokumentacji.

## TBA-12 — Aktualizacje OTA

**Stan:** 🟡 Częściowo (0.7.139).
- **Zrobione (0.7.139):** aktualizacja prosto z wydań na GitHubie (HTTPS, wybór wersji testowych), podmiana wszystkich programów w `/system`, aktualizacja systemu w Hollow Star VM. Pliki sprawdza SHA-256 z tego samego wydania.
- **Zrobione (z etapem 2 Guardiana):** lista sum musi mieć podpis Ed25519 i zawierać `version`. Każde wydanie trzeba podpisać poleceniem `tools/sign-release.sh <wersja> --publish`, bo GitHub nie ma klucza; bez tego Aktualizacja je odrzuca.
- **Zrobione (0.7.99):** nieblokująca aplikacja `Aktualizacja` (`apps/utilities/update`) ze strumieniowym pobieraniem/kopiowaniem w porcjach `256 KiB` i paskiem postępu, weryfikacją SHA-256 i nagłówka ELF przed zapisem, atomową podmianą `kernel-<arch>.elf` (z zachowaniem `kernel-<arch>.old.elf`), synchronizacją `/system/tray/*`, `/system/bin/*` i `/system/etc/*` przez `system-<arch>.hspkg` oraz zachowaniem `/user` i innych partycji.
- **Brakuje:** automatycznego powrotu w GRUB-ie po nieudanym starcie.
- Pobieranie z GitHub Releases, osobno dla `x86` i `x86_64`.
- Weryfikacja podpisu przez Guardiana przed zapisem.
- Dwa zestawy systemu na dysku. Po nieudanym starcie program rozruchowy wraca do poprzedniego.
- Aktualizacja nie rusza `/user` ani partycji innych systemów. Wymaga podłączonej ładowarki lub wystarczającej baterii.
- **Gotowe, gdy:** uszkodzona aktualizacja kończy się automatycznym powrotem do działającej wersji.

## TBA-13 — Kompozycje systemu

**Stan:** 🟡 Częściowo. Są kolory akcentu i motywy dźwięków `.stheme`. Brakuje formatu `.hstheme`.
- Format `.hstheme` i schematy kolorów zgodne z Deckiem, więc motywy można przenosić.
- Dodatkowo na PC: wygląd ramek okien i tapety dla różnych proporcji ekranu.
- Na słabszych komputerach motyw bez rozmycia i przezroczystości.
- **Gotowe, gdy:** zmiana motywu od razu zmienia wszystkie otwarte okna i przetrwa restart.

## TBA-14 — Dokumentacja dla ludzi i agentów AI

**Stan:** ✅ Gotowe (0.7.30 + osobne repozytorium `hollow-star-os-docs` w 0.7.95+).
- **Zrobione:** `docs/guides/` (`apps.md`, `porting-linux.md`, `drivers.md`, `README.md`), przykład `apps/hello-window`, `tools/new-app.sh`, `tools/agent-check.sh`, lista `apps/disk-apps.txt`, wskazówki w `AGENTS.md` oraz pełna dokumentacja dla początkujących (EN/PL ze zrzutami ekranu i próbkami kodu) i oddzielny folder `agentic/` dla agentów AI w repozytorium `hollow-star-os-docs`.

Trzy poradniki w `docs/guides/`:
- **Portowanie sterowników:** skąd wziąć opis sprzętu, jak przenieść sterownik z Linuksa do Ring 3, dostęp do portów, MMIO, DMA i przerwań, testy w QEMU i na prawdziwym komputerze.
- **Tworzenie aplikacji:** od pustego katalogu do okna na pulpicie i paczki `.hsapp`.
- **Portowanie aplikacji z Linuksa:** kompilacja z `libdelta-posix`, typowe błędy i brakujące funkcje.

Każdy poradnik ma dwie części o tej samej treści technicznej:
- **Dla ludzi:** wyjaśnienia, rysunki i przykład prowadzony krok po kroku.
- **Dla agentów AI:** krótka instrukcja z dokładnymi poleceniami, listą plików do zmiany, zakazami i sposobem sprawdzenia wyniku. `AGENTS.md` wskazuje, kiedy którą przeczytać.

Dodatkowe zasady:
- Przykłady są prawdziwym kodem w repozytorium i budują się w `./delta.sh ci`, więc się nie dezaktualizują.
- Przy portowaniu trzeba sprawdzić licencję. Kodu na samej GPL-2.0, czyli większości sterowników Linuksa, nie wolno wkleić do projektu na GPL-3. Taki sterownik pisze się od nowa na podstawie dokumentacji sprzętu.
- **Gotowe, gdy:** nowa osoba i agent AI, korzystając tylko z poradników, przeniosą po jednym prostym sterowniku i jednej aplikacji.

## TBA-15 — Programy z Linuksa w oknach

**Stan:** 🟡 W toku. Kierunek zmieniony 2026-12-25: zamiast jądra Linuksa w Ring 3 tłumaczymy jego wywołania systemowe, podobnie jak FreeBSD. Warstwa nazywa się **lin-compat**. Zużywa to mniej pamięci, a programy widzą te same pliki, okna i sieć co nasze.

- **Jak działa:** `linux <program>` (`lin-compat`) ładuje program i `ld-linux` do swojego procesu. Jądro odsyła jego `syscall` do obsługi w tym samym procesie, a ta używa `libdelta-posix`. Wszystko działa w Ring 3, z prawami konta.
- **Pliki:** system Linuksa leży w `/user/linux`, wspólny dla kont, a zmienia go tylko administrator. Czego tam nie ma, bierze się z naszego systemu, ale `PATH` ma tylko programy Linuksa. Inny folder wybiera program Linux albo `lin-compat`.
- **Etapy:**
  1. **Programy tekstowe `x86_64`. Gotowe w 0.7.158:** programy statyczne i dynamiczne (glibc), `fork`, `execve`, potoki, sygnały, Bash w Terminalu. Test smoke uruchamia mały program dla Linuksa.
  2. **Systemy z archiwów. Gotowe w 0.7.168** (od 0.7.159 do 0.7.167 była to paczka z Debianem). `lin-compat` jest częścią systemu bez żadnego Linuksa: włącza zgodność w jądrze (domyślnie wyłączona, zmienia ją tylko administrator), pobiera archiwum z plikami (Debian, Ubuntu, Alpine, własny adres albo plik tar, tar.gz, tar.xz) i instaluje je tam, gdzie wskaże użytkownik. To samo robi program Linux w oknie. Można mieć kilka systemów. Dowiązania twarde są kopiami, a prawa plików nie są zapisywane.
     - `linux` otwiera powłokę systemu, a `apt install <paczka>` instaluje, gdy konto jest administratorem.
     - **Opcje:** `linux --help` i `lin-compat set`: czyj OpenGL, jakie pliki widać, użytkownik `root`, zgłaszanie brakujących wywołań, folder startowy, inny system.
     - **Pełny Debian:** `linux -f` albo przycisk w programie Linux dodaje podręczniki, języki i zwykłe programy (`man`, `nano`, `python3`, `perl`, `ssh`, `curl`…). Sprawdzone na próbnym repozytorium. ⬜ Próba na serwerach Debiana. Bez systemd i jądra, bo komputer uruchamia Hollow Star OS.
     - ⬜ Próba z Ubuntu i Alpine (sprawdzony jest Debian).
  3. **Wątki (`clone`, `futex`) i zapisywalne mapowania plików. Gotowe w 0.7.159.** Wywołania systemowe jednego programu wykonują się po kolei, a program widzi jeden procesor. `/dev/ptmx` i `memfd_create` działają od 0.7.166. `epoll`, `eventfd` i `timerfd` od 0.7.181. Zostaje przekazywanie deskryptorów.
  4. Okna: Wayland i X11 przez serwer z TBA-7, dźwięk, pozycje w menu Start. **Okna X11 działają od 0.7.164** (`es2gears_x11` z Ubuntu bez zmian); Wayland czeka na przekazywanie deskryptorów. **Folder Linux w Start, znaczek z pingwinem i program Linux (miejsce systemu, kopia, aktualizacja, terminal). Gotowe w 0.7.165.** Zostają ikony z plików `.desktop`.
  6. **Grafika i obliczenia** (prośba użytkownika z 25 grudnia 2026). Programy z Linuksa korzystają z naszych bibliotek, więc w Hollow Star VM liczy i rysuje Mac:
     - **OpenCL 1.2, OpenGL ES 2.0 i EGL. Gotowe w 0.7.164.**
     - **Kilka kontekstów naraz i okna Wayland w EGL. Gotowe w 0.7.209** (`lin-compat/libs/egl.c`: `EGL_PLATFORM_WAYLAND_KHR`, do 16 kontekstów).
     - **Zwykły OpenGL 4.5 (`libGL.so.1`, GLX) na Mesie z Debiana. Gotowe w 0.7.166** (`glxgears`, `glxinfo`), rysuje procesor. Od 0.7.168 instaluje ją `linux -m`. ⬜ Potem własny na wspólnym kodzie z ES, żeby rysował Mac.
     - **Vulkan 1.4 przez lavapipe z Mesy (procesor). Gotowe w 0.7.166** (`vkcube`). **Na karcie Maca od 0.7.235** (własny sterownik, MoltenVK w Hollow Star VM 0.6.0).
  5. Programy 32-bitowe (`i386`): `int 0x80` i `gs`, także na netbookach 32-bitowych.
- **Licencje:** kod powstaje z opisów wywołań (man-pages, System V ABI), nie z jądra Linuksa (GPL-2.0).
- **Gotowe, gdy:** niezmieniony program graficzny z Debiana działa w oknie obok Terminala Hollow Star OS na `x86` i `x86_64`.

## TBA-16 — Programy z macOS w oknach

**Stan:** ⬜ Nierozpoczęty.
Ten sam mechanizm co w TBA-15, ale gościem jest XNU, czyli jądro macOS. To etap badawczy i może się nie udać.

- **Kodu xnulinux nie da się użyć wprost:** działa tylko na ARM64, a jego wymagania to 16 GB RAM. Dla PC trzeba przygotować XNU w wersji `x86_64`.
- **Tylko `x86_64`:** ostatnią wersją macOS dla procesorów Intel jest macOS 26. Starsze komputery wymagają starszych wersji. Netbooki 32-bitowe odpadają.
- **Okna:** macOS sam składa cały pulpit w jeden obraz. Mały program wewnątrz macOS musi przechwytywać każde okno osobno, przekazywać je do `svc.desktop` i odsyłać kliknięcia oraz klawisze. Dock i pulpit macOS pozostają ukryte.
- **Licencje:** użytkownik dostarcza własną instalację macOS, a projekt nie rozpowszechnia plików Apple. Licencja macOS pozwala na instalację tylko na komputerach Apple. XNU (APSL-2.0) pozostaje osobnym programem.
- **Etapy:** 16.1 start XNU do konsoli, 16.2 pulpit macOS w jednym oknie do testów, 16.3 osobne okna programów.
- **Gotowe, gdy:** TextEdit z macOS działa w osobnym oknie na pulpicie Hollow Star OS.

## TBA-17 — Interaktywne widżety

**Stan:** ⬜ Nierozpoczęty.
Małe programy na pulpicie, które pokazują dane i reagują na kliknięcia, przewijanie i klawiaturę.
- **Tworzenie:** widżet to paczka `.hsapp` z opisem wyglądu w Neutronie i krótkim kodem. SDK (TBA-10) daje szablon i podgląd na żywo, a poradniki (TBA-14) opisują tworzenie dla ludzi i agentów AI.
- **Interakcja:** przyciski, przełączniki, suwaki, listy i pola tekstowe działają bez otwierania aplikacji.
- **Na pulpicie:** dodawanie z galerii, przeciąganie, zmiana rozmiaru i ustawienia każdego widżetu. Układ przetrwa restart. Widżety leżą pod oknami i nie zasłaniają ikon.
- **Na start:** zegar, kalendarz, notatka, odtwarzacz muzyki, stan komputera i bateria.
- Każdy widżet to osobny proces z własnymi uprawnieniami (TBA-5), więc jego awaria nie psuje pulpitu. Zasłonięte widżety nie zużywają procesora.
- **Gotowe, gdy:** użytkownik zrobi z szablonu własny widżet z przyciskiem, a ten działa na pulpicie także po restarcie.

## TBA-18 — Usługa instalatora `.hspkg`

**Stan:** 🟡 Etap 2 (dodatki) gotowy w 0.7.29, etap 1 (sterowniki) czeka na ładowanie `.dkex`.
- **Zrobione (0.7.29):** format `.hspkg` w `fs/src/package.rs` (nagłówek `HSPKG`, opis `klucz=wartość`, `file=<rozmiar> <sha256> <ścieżka>`, potem pliki), `tools/hspkg.py` i `./delta.sh pack` do pakowania, program Paczki (Narzędzia, Ustawienia > Ogólne > Paczki). Pliki trafiają tylko do `/user/apps`, `/user/sounds` i `/user/Fonts`, więc paczka nie zmienia systemu. Wszystkie sumy SHA-256 są sprawdzane przed zapisem, a nieudana instalacja usuwa zapisane pliki. Opis zainstalowanej paczki zostaje w `/user/packages/<nazwa>.list`. Usuwanie pyta drugi raz i odmawia, gdy inna paczka jej potrzebuje.
- **Zrobione (z etapem 2 Guardiana):** podpisy paczek i sterowników, polecenie `hspkg`.
- **Brakuje:** egzekwowania uprawnień (TBA-5; teraz tylko pokazane) oraz stron paczek w Ustawieniach i Pomocy. Paczki mogą mieć dowolny rozmiar od 0.7.123. (Ikony aplikacji użytkownika w Start działają od 0.7.95, instalacja per-użytkownik bez administratora od 0.7.97, a paczki `arch=x86` na `x86_64` od 0.7.103.)

Docelowo usługa `svc.installer` w Ring 3 instaluje paczki `.hspkg`. Tylko ona może zapisywać zainstalowane składniki systemu.
- **Etap 1, sterowniki:** paczka zawiera sterownik `.dkex` dla `x86` i `x86_64` oraz listę obsługiwanych urządzeń PCI i USB. Instalator proponuje tylko sterowniki pasujące do komputera.
- **Etap 2, dodatki:** kompozycje `.hstheme` (TBA-13), dźwięki `.stheme` i aplikacje `.hsapp`, także kilka naraz w jednej paczce.
- **Opis paczki:** nazwa, wersja, autor, architektura, wymagane paczki, potrzebne uprawnienia (TBA-5) i suma kontrolna każdego pliku.
- **Instalowanie:** podwójne kliknięcie w Plikach pokazuje zawartość i uprawnienia, a użytkownik potwierdza. Przerwana instalacja nie zostawia zmian.
- **Bezpieczeństwo:** Guardian (TBA-9) sprawdza podpis. Jeśli nowy sterownik się zawiesza, system wraca do poprzedniego.
- **Ustawienia:** lista zainstalowanych paczek z aktualizacją i usuwaniem. Paczka może dodać własne strony do Ustawień i Pomocy.
- `./delta.sh` dostaje polecenie do pakowania `.hspkg`.
- **Gotowe, gdy:** sterownik z paczki działa po restarcie, a po jego usunięciu system wraca do poprzedniego stanu.

## TBA-19 — Zwykłe komputery (amd64)

**Stan:** 🟡 Częściowo. Gotowe: USB 3 i EHCI (w QEMU), start z UEFI i BIOS, dyski SATA, wiele procesorów, pendrive'y z MBR i GPT. Brakuje NVMe, pamięci powyżej 4 GiB, dużych ekranów i zapisu na pendrive.

Standard ma działać też na zwykłych komputerach stacjonarnych i laptopach, nie tylko na netbookach.

- **Gotowe:** USB 3 (xHCI) i EHCI (`drv-usb`, sprawdzone w QEMU), start z UEFI i BIOS, dyski SATA, wiele procesorów.
- **EHCI do sprawdzenia:** komputer z Intel Core z lat 2010–2012. QEMU nie ma wolniejszych urządzeń za hubem EHCI.
- **Pendrive'y (gotowe, sprawdzone w QEMU):** FAT32, DeltaFS i ext2 z tabelą MBR albo bez niej. GPT działa od wersji 0.5.5. Brakuje exFAT i NTFS.
- **Dyski NVMe.**
- **Pamięć powyżej 4 GiB:** jądro używa teraz tylko pierwszych 4 GiB.
- **Duże ekrany:** większe czcionki i ikony na ekranach 4K.
- **Pendrive z zapisem:** teraz system z pendrive'a działa z pamięci i zapomina pliki.

## TBA-20 — Grafika wektorowa

**Stan:** 🟡 Częściowo. Gotowe: `userland/libvector` i test ikon w Testach. Brakuje krzywych, ikon i czcionek w każdej wielkości oraz SVG.

Ikony i czcionki są już zapisane jako kształty (`icons.txt`, `glyphs.txt`), ale zamieniają się w obrazki podczas budowania systemu. Działający system umie je tylko zmniejszać.

- **Gotowe:** `userland/libvector` rysuje linie, koła, wielokąty i przejścia kolorów z gładkimi krawędziami, na liczbach całkowitych (programy nie używają FPU). Program `Tests.hsapp` pokazuje ikony w każdej wielkości i mierzy prędkość. Trafia na pulpit tylko z `TESTS=1`.
- **Krzywe** i połączenie z `libdelta-ui`, jeśli netbook okaże się dość szybki.
- **Ikony i czcionki w każdej wielkości:** ostre także na dużych ekranach (razem z TBA-19). Gotowe obrazki zostają w pamięci, żeby nie spowalniać netbooków.
- **Pliki SVG:** podgląd prostych obrazków z Plików oraz ikony programów z `.hspkg`.
- **Gotowe, gdy:** ikona powiększona do 256 pikseli ma gładkie krawędzie, a przeciąganie okien na netbooku nie zwalnia.

## TBA-21 — Wi-Fi i sieć przewodowa

**Stan:** 🟡 W toku (0.7.15, stos TCP/IP od 0.7.44).

- **Gotowe:** `drv-net` z kartami Intel PRO/1000 (`e1000`, QEMU), Realtek RTL8139 oraz RTL8101E/8102E/8168 (ten ostatni bez testu na sprzęcie). Od 0.7.71 także Intel 82575/82576/I210/I211/I350 (`igb`) i Intel PRO/100 (`e100`), oba sprawdzone w QEMU, oraz Atheros AR8131/AR8132 (`atheros`, w tym `1969:1062` z netbooka, działa od 0.7.72). Od 0.7.44 sterownik jest usługą gniazd `svc.net` ze stosem `userland/netstack` (w Ring 3, nie w jądrze): ARP, IPv4, ping (ICMP echo), UDP, DHCP i TCP (łączenie, nasłuch i przyjmowanie połączeń, ponowne wysyłanie zgubionych segmentów, okno drugiej strony, FIN i RST), do 32 gniazd naraz. Programy w Ruście używają `libdelta::net` (gniazda, DNS, ping, HTTP), programy w C gniazd BSD z `libdelta-posix` (od 0.7.45: `socket`, `connect`, `bind`, `listen`, `accept`, `send`/`recv`, `sendto`/`recvfrom`, `getaddrinfo`, `gethostbyname`, `inet_*`, `poll` i `select`), powłoka ma `net`, `host`, `ping` i `wget`. `Aktualizacja` pobiera system przez gniazda z adresu w `/user/config/update-url` i sprawdza SHA-256. Test dymny w QEMU na obu architekturach: ping do `10.0.2.2`, pobranie pliku po TCP z serwera na komputerze testującym i program w C `NetTest` (TCP między dwoma procesami, UDP, `select`, odmowa połączenia, ping). Pobieranie w QEMU: ok. 4,5 MB/s. Nie sprawdzone na prawdziwej karcie.
- **Następne:** AR8151/AR8152, przerwania karty zamiast odpytywania, okno większe niż 64 KiB i kontrola przeciążenia, potem HTTPS (bez TLS aktualizacje sprawdza tylko SHA-256 z tego samego serwera; podpis Ed25519 przyjdzie z Guardianem).

Netbook testowy (eMachines eM250) ma dwie karty:

- **Ethernet** Atheros `1969:1062`: w 0.7.71 nie działał na netbooku; 0.7.72 budzi kartę i PHY (D0, oszczędzanie energii, zegary) i zapisuje stan karty w raporcie testów; na netbooku działa (kabel, DHCP, brama odpowiada).
- **Wi-Fi** Broadcom `14e4:4315` (BCM4312): potrzebuje zamkniętego firmware, którego nie można dołączyć do systemu. Użytkownik musi dodać go sam. Do tego skanowanie sieci i WPA2.
- Przyciski i ustawienia sieci pojawiają się dopiero, gdy działa sterownik.
- **Ustawienia sieci (0.7.80):** strona `Ustawienia → Sieć` pokazuje kartę, kabel, adres, maskę, bramę i serwer DNS. Tylko administrator wybiera: automatycznie (DHCP), stały adres albo wyłączenie sieci. Zapisuje to w `/system/config/network.cfg`, do którego zwykłe konta nie mogą pisać (sprawdza serwer plików), a `svc.net` czyta plik przy starcie i po `MSG_NET_RELOAD`. Program `Sieć` (Narzędzia) daje wszystkim stan karty, ping, pytanie DNS, sprawdzenie portu TCP i pomiar prędkości pobierania.
- **Wi-Fi, gdy będzie sterownik:** zwykły użytkownik ma móc tylko łączyć się z siecią Wi-Fi (wybór sieci i hasło), a resztę ustawień zmienia administrator. Sterownika Wi-Fi jeszcze nie ma, więc tej części nie widać.

## TBA-22 — Szybsze programy ARM64

**Stan:** ⬜ Nierozpoczęty.

M7 uruchamia programy z Decka w interpreterze. W QEMU wykonuje on około 8 milionów instrukcji na sekundę, więc proste programy (`Hello`) działają, ale `Terminal` z Decka z rozmytym tłem (`frost_box`) reaguje na klawisze po kilku sekundach.

- **Tłumaczenie bloków:** ciągi instrukcji ARM64 tłumaczone raz na kod `x86` i trzymane w pamięci (strony `VmAllocate` + `VmProtect` RX, nigdy zapisywalne i wykonywalne naraz).
- **Szybkie funkcje:** rysowanie i rozmycie z `libdelta-ui` Decka zastąpione naszymi, gdy program ich używa.
- **Tytuły okien:** okno programu z Decka pokazuje jego nazwę zamiast „Program”.
- **Gotowe, gdy:** `Terminal` z Decka na netbooku pokazuje wpisany znak od razu.

## TBA-23 — Vulkan

**Stan:** 🟡 Częściowo (od 0.7.34). Programy z Linuksa mają w Hollow Star VM Vulkan 1.3 na karcie Maca (0.7.235, własny sterownik w `lin-compat/libs/vulkan`, MoltenVK w aplikacji). Gotowy programowy Vulkan 1.0 w Ruście (`userland/libvulkan`, na `libgl`): instancja, procesor jako urządzenie, kolejka, potoki ze stałymi krokami zamiast shaderów, bufory poleceń, rysowanie z indeksami. Przykład `VkCube` obraca sześcian w oknie w QEMU (ok. 22 klatki/s). Brakuje interfejsu C (`vkCreateInstance`) w `libvulkan.dylib`, shaderów SPIR-V, swapchainu w kompozytorze i sterowników kart.

Netbooki (GMA 950 i 3150) nie znają Vulkana, więc dotyczy to zwykłych komputerów z TBA-19.

- **Programowy Vulkan:** `libvulkan.dylib` rysujący procesorem, jak OpenGL ES 1.0 w `userland/libgl`, żeby programy z Vulkanem uruchamiały się wszędzie, choć wolno.
- **Sterowniki kart:** sprzętowy Vulkan najpierw dla Intel HD Graphics (od Ivy Bridge) przez `svc.gpu`, potem AMD. Sterownik działa w Ring 3, a pamięć karty dostaje przez `Shm`.
- **Okna:** obraz z Vulkana (swapchain) trafia do kompozytora pulpitu bez kopiowania.
- **Wydajność:** karta Wydajność w Zadaniach pokazuje obciążenie karty graficznej.
- **Gotowe, gdy:** przykładowy program z obracającym się sześcianem działa w oknie na komputerze z Intel HD i programowo w QEMU.

## TBA-24 — Sterowniki z paczek

**Stan:** 🟡 Częściowo (od 0.7.35, prośba użytkownika z 5 grudnia 2026). Sterowniki urządzeń PCI bez wbudowanego sterownika są zwykłymi programami w `/system/Library/Extensions/<Nazwa>.dkex/` (`Info` z liniami `match=` i `exec`). Uruchamia je `init`, a jądro tylko sprawdza, czy urządzenie jest wolne. Instaluje się je paczką `.hspkg` (okno Pakiety ostrzega i pyta dwa razy). Sterowniki spoza projektu są w osobnym repozytorium `~/project/hollow-star-drivers` (przykład `drv-edu`, sprawdzony w QEMU na x86 i x86_64). W projekcie zostają tylko ważne sterowniki i te od użytkownika.

- **Brakuje:** uruchamiania sterownika od razu po instalacji (bez restartu), ponownego startu po awarii, urządzeń spoza PCI (USB), repozytorium na GitHubie (tylko za zgodą użytkownika) i podpisów paczek.
- **Aplikacje:** tak samo bez zmian w jądrze; przykład programu budowanego poza projektem jeszcze nie istnieje.
- **Gotowe, gdy:** sterownik prawdziwej karty z osobnego repozytorium działa na komputerze po instalacji paczki.

## TBA-25 — NVIDIA GeForce 9600 GT (później)

**Stan:** ⬜ Później (prośba użytkownika z 5 grudnia 2026). Karta 9600 GT 512 MB (układ G94, rodzina Tesla, PCI `10de:0622`).

- **Vulkan:** ta karta nie zna Vulkana (tylko OpenGL 3.3), więc programy z Vulkanem działają na niej programowo (`userland/libvulkan`).
- **Sterownik:** z paczki (TBA-24), w `hollow-star-drivers`: najpierw ustawienie trybu obrazu i duża rozdzielczość, potem kopiowanie i wypełnianie prostokątów (2D). Wiedza o rejestrach z dokumentacji projektu nouveau i envytools (licencja MIT); nie kopiować kodu GPL-2.0.
- **Gotowe, gdy:** pulpit działa na tej karcie w natywnej rozdzielczości monitora.
