# Planowane funkcje (`TBA`) — Hollow Star OS (Standard, PC i netbooki)

Plan funkcji po kamieniach milowych z [MILESTONES.md](MILESTONES.md). Dokument powstał z `hollow-star-os-plus/docs/features_tba.md` i zachowuje tę samą numerację, więc `TBA-5` oznacza tu to samo co w Plusie. Treść jest dostosowana do komputerów `x86` i `x86_64`.

> Zasady bez zmian: żadnych adresów sprzętu w `kernel/`, sterowniki w Ring 3, zgodność z kanonicznym `delta-abi` i przechodzące `./delta.sh ci` na obu architekturach. Wersje według `MAJOR.MINOR.PATCH`: etap `TBA-*` podnosi `MINOR`, poprawka podnosi `PATCH`.
>
> Jeśli etapu nie da się skończyć za jednym razem, brakującą część dopisujemy tutaj.

## Najważniejsze różnice względem Plusa

| Temat | Plus (Raspberry Pi) | Standard (PC) |
| :--- | :--- | :--- |
| Aplikacje | Jedna na pełnym ekranie | Wiele okien naraz, pasek zadań, `Alt+Tab` |
| Aplikacje w tle | Zamrażane jak w iOS | Działają dalej; na dysk trafia tylko nieużywana pamięć |
| Wejście | USB przez DWC2 | Wbudowana klawiatura i touchpad PS/2, USB przez UHCI/OHCI/EHCI |
| Grafika | VideoCore IV (`drv-v3d`) | VBE/GOP i CPU, potem Intel GMA |
| Dysk | Karta SD rośnie przy pierwszym starcie | Instalator na dysk HDD/SSD, także obok innego systemu |
| Zasilanie | Układy UPS na I2C | Bateria, pokrywa i uśpienie przez ACPI |

## Przegląd

| Etap | Nazwa | Wymaga | Cel |
| :--- | :--- | :--- | :--- |
| **TBA-0** | Klawiatura, touchpad i mysz | M6 | Wejście działa na prawdziwym netbooku bez podłączania czegokolwiek |
| **TBA-1** | Boot logo, rozdzielczość i pulpit z oknami | M6 | Pulpit PC z Topbarem, Dockiem, oknem Start i wieloma oknami |
| **TBA-1.5** | Instalator na dysk | M5, M6 | Instalacja z pendrive'a bez uszkodzenia istniejących partycji |
| **TBA-2** | DWM i grafika GPU | TBA-1 | Płynna kompozycja okien, na początku na CPU, potem na Intel GMA |
| **TBA-3** | Framework Neutron | TBA-1 | Wspólne kontrolki i style podobne do CSS |
| **TBA-4** | Użytkownicy i ekran logowania | M5, M6 | Konta, hasła i oddzielne katalogi domowe |
| **TBA-5** | Sandbox aplikacji | M4, TBA-4 | Aplikacja ma dostęp tylko do tego, co zadeklarowała |
| **TBA-6** | Pamięć wymiany i oszczędzanie energii | M5 | Dużo okien przy 256 MiB – 1 GiB RAM, uśpienie, stan baterii |
| **TBA-7** | Portowanie z Linuksa, BusyBox i Bash | M5 | Programy z kodu źródłowego jako `.hsapp` dla `x86` i `x86_64` |
| **TBA-8** | Receptury budowania | M5 | Jedno polecenie od źródeł do obrazu `.iso` |
| **TBA-9** | Guardian | TBA-5 | Podpisy sterowników, firewall i skaner integralności |
| **TBA-10** | SDK i zdalny debugger | Sieć | Wgrywanie i debugowanie aplikacji przez Ethernet |
| **TBA-11** | Kod czytelny dla ludzi | — | Projekt da się utrzymać bez AI |
| **TBA-12** | Aktualizacje OTA | TBA-9, sieć | Podpisane aktualizacje z powrotem do poprzedniej wersji |
| **TBA-13** | Kompozycje systemu | TBA-1 | Motywy `.hstheme` zgodne z Plusem |

Wszystkie etapy mają status **planowany**.

---

## TBA-0 — Klawiatura, touchpad i mysz
- `drv-ps2`: kontroler i8042, klawiatura (także klawisze `Fn` zgłaszane jako zwykłe kody) i touchpad. Najpierw zwykły tryb myszy PS/2, potem protokoły Synaptics, ALPS i Elantech: przewijanie dwoma palcami i stuknięcie jako klik.
- `drv-usb`: kontrolery UHCI, OHCI i EHCI znalezione na PCI, z obsługą podłączania w trakcie pracy. Raporty HID dekoduje `delta_abi::hid`, wspólne z Plusem.
- Zdarzenia takie jak w Plusie: `PointerPacket`, `PointerClick`, `PointerDrag`, `Scroll`, `Super`.
- Diagnostyka wejścia w Ustawieniach i na ekranie, gdy nie wykryto klawiatury. Netbooki nie mają portu szeregowego.
- **Gotowe, gdy:** na fizycznym netbooku działa wbudowana klawiatura i touchpad oraz mysz USB, a w QEMU przechodzą testy PS/2 i USB.

## TBA-1 — Boot logo, rozdzielczość i pulpit z oknami
- **Boot logo** z paskiem postępu zamiast logów; logi pod klawiszem `Esc`.
- **Rozdzielczość:** natywny tryb matrycy (`1024×600`, `1280×800`, `1366×768`) wybierany przy starcie przez VBE lub GOP. Zmiana w Ustawieniach działa po restarcie, bo VBE i GOP są dostępne tylko podczas rozruchu. Zmiana na żywo wymaga sterownika karty graficznej (TBA-2).
- **Pulpit:** Topbar (po lewej `★` i menu aktywnej aplikacji, po prawej zegar, bateria i sieć), duży zegar z datą i okno Start.
- **Okna:** przesuwanie, zmiana rozmiaru, minimalizacja, maksymalizacja i przyciąganie do krawędzi. Dock pozostaje widoczny i pokazuje otwarte aplikacje. `Alt+Tab` przełącza okna.
- Na ekranach o wysokości 600 px maksymalizacja chowa Dock, żeby nie zabierał miejsca.
- Bateria, Wi-Fi i Bluetooth pojawiają się tylko po wykryciu sprzętu.
- **Gotowe, gdy:** trzy aplikacje działają w osobnych oknach, a muzyka gra w tle podczas przełączania.

## TBA-1.5 — Instalator na dysk
Odpowiednik automatycznego powiększania `/user` z Plusa. Na PC system nie może sam zająć całego dysku, bo często jest tam Windows lub Linux.
- Start z pendrive'a w trybie live, a instalacja jako osobna aplikacja.
- Widok dysków i partycji (MBR i GPT). Do wyboru: wolne miejsce, wskazana partycja albo cały dysk.
- Przed zapisem podsumowanie z listą partycji, które zostaną usunięte, i osobne potwierdzenie.
- Rozruch BIOS i UEFI (`BOOTIA32.EFI`, `BOOTX64.EFI`) z zachowaniem wpisu istniejącego systemu.
- `/user` zajmuje wybrane miejsce. DeltaFS v2 z Plusa znosi limit 1 GiB.
- **Gotowe, gdy:** instalacja obok innego systemu w QEMU pozostawia tamten system sprawny.

## TBA-2 — DWM i grafika GPU
- **2.1 CPU:** kompozycja tylko zmienionych obszarów, animacje taktowane czasem (`libdelta_ui::anim` z Plusa). SSE2 tam, gdzie procesor je ma.
- **2.2 Tryb graficzny:** `drv-gma` dla Intel GMA 950 i 3150, czyli układów z większości netbooków. Zmiana rozdzielczości na żywo, VSync i sprzętowy kursor.
- **2.3 Akceleracja:** kopiowanie i wypełnianie przez blitter, potem mieszanie warstw i blur na potoku 3D.
- Każdy inny układ (Radeon, GeForce, VIA) działa przez VBE/GOP i CPU. Protokół `svc.gpu` jest wspólny z Plusem.
- **Gotowe, gdy:** przesuwanie okna nie rwie obrazu na Atomie N270, a brak sterownika GPU nie blokuje pulpitu.

## TBA-3 — Framework Neutron
- `libneutron.dylib`: cykl życia aplikacji, kontrolki, listy, okna dialogowe i menu w Topbarze.
- Arkusze stylów podobne do CSS (`flex`, `grid`, `padding`, `border-radius`, `transition`).
- Układ musi reagować na zmianę rozmiaru okna, czego Plus nie potrzebuje.
- API zgodne z Plusem, żeby ta sama aplikacja kompilowała się dla ARM64, `x86` i `x86_64`.
- **Gotowe, gdy:** jedna aplikacja systemowa działa na Neutronie w oknie o zmiennym rozmiarze.

## TBA-4 — Użytkownicy i ekran logowania
- `uid` i `gid` procesów, przekazywane przez jądro w IPC, żeby serwery nie ufały deklaracjom klienta.
- Konto `root` i konta użytkowników z katalogami `/user/home/<nazwa>/`.
- Ekran logowania po boot logo oraz blokada po zamknięciu pokrywy i po wybudzeniu.
- **Gotowe, gdy:** zwykły użytkownik nie może pisać do `/system` ani do cudzego katalogu.

## TBA-5 — Sandbox aplikacji
- Uprawnienia w `Info.plist` paczki `.hsapp`: pliki, dźwięk, sieć, USB, uruchamianie procesów.
- Sprawdzanie w jądrze i w `vfsd`, pytanie o zgodę w oknie dialogowym.
- Te same reguły obowiązują aplikacje ARM64 uruchamiane przez `compat-arm64`.
- **Gotowe, gdy:** aplikacja testowa nie odczyta plików innej aplikacji, także po tłumaczeniu z ARM64.

## TBA-6 — Pamięć wymiany i oszczędzanie energii
W Plusie aplikacje w tle są zamrażane. Na PC okna w tle mają działać dalej, więc oszczędzamy inaczej.
- **Pamięć wymiany:** przy braku RAM jądro zapisuje na dysk strony najdłużej nieużywane. Sterowniki, kompozytor i dźwięk zostają w RAM.
- Zminimalizowane okna dostają niższy priorytet, ale nie są zatrzymywane.
- **Bateria:** poziom i ładowanie z ACPI, zgłaszane przez `svc.power` tym samym pakietem co w Plusie.
- **Uśpienie:** zamknięcie pokrywy usypia komputer (ACPI S3). Hibernacja w późniejszym etapie.
- **Procesor:** niższe taktowanie przy bezczynności (SpeedStep, PowerNow!) i kontrola temperatury.
- **Gotowe, gdy:** przy 256 MiB RAM można otworzyć więcej okien, niż mieści pamięć, a dźwięk się nie zacina.

## TBA-7 — Portowanie z Linuksa, BusyBox i Bash
- `libdelta-posix`: pliki, potoki, `malloc`, wątki i gniazda.
- BusyBox lub Toybox oraz Bash w Terminalu.
- Warstwa podobna do SDL dla prostych gier i programów graficznych w oknie.
- Kompilacja dla `i686` i `x86_64`. Paczka może zawierać obie wersje i wersję ARM64.
- Chodzi o kompilację ze źródeł. Gotowych plików binarnych z Linuksa system nie uruchamia.
- **Gotowe, gdy:** skrypt Bash z potokami działa w Terminalu, a jeden program graficzny z Linuksa działa jako `.hsapp`.

## TBA-8 — Receptury budowania
- Jedno polecenie na macOS i Linuksie buduje jądro, aplikacje i obrazy `.iso` dla obu architektur.
- Pliki `recipes/apps/*.toml` opisują źródło, łatki i pakowanie aplikacji.
- **Gotowe, gdy:** czysty system zbuduje obraz i dwie aplikacje z receptur.

## TBA-9 — Guardian
- Podpisy Ed25519 dla sterowników `.dkex`, bibliotek i aplikacji, z trybem deweloperskim dla `root`.
- Firewall z regułami dla każdej aplikacji.
- Skaner plików z pendrive'ów i sumy kontrolne `/system`, z niskim priorytetem.
- **Gotowe, gdy:** zmieniony `.dkex` nie zostanie załadowany.

## TBA-10 — SDK i zdalny debugger
- `delta-sdk` z szablonami aplikacji i pakowaniem `.hsapp`.
- Wgrywanie, uruchamianie i logi przez Ethernet z komputera z macOS lub Linuksem.
- Dostęp tylko po zalogowaniu hasłem administratora. Domyślnie wyłączony.
- Podgląd procesów, wątków na każdym rdzeniu, pamięci i dysku. Ten sam program obsługuje Plusa.
- **Gotowe, gdy:** połączenie bez hasła jest odrzucane, a z hasłem można uruchomić aplikację i zobaczyć jej logi.

## TBA-11 — Kod czytelny dla ludzi
- Krótkie moduły, nazwane stałe, komentarze wyjaśniające nietypowe zachowanie sprzętu.
- Mapa kodu od rozruchu do pulpitu i lista kroków debugowania.
- **Gotowe, gdy:** nowa osoba prześledzi start systemu na podstawie samej dokumentacji.

## TBA-12 — Aktualizacje OTA
- Pobieranie z GitHub Releases, osobno dla `x86` i `x86_64`.
- Weryfikacja podpisu przez Guardiana przed zapisem.
- Dwa zestawy systemu na dysku. Po nieudanym starcie program rozruchowy wraca do poprzedniego.
- Aktualizacja nie rusza `/user` ani partycji innych systemów. Wymaga podłączonej ładowarki lub wystarczającej baterii.
- **Gotowe, gdy:** uszkodzona aktualizacja kończy się automatycznym powrotem do działającej wersji.

## TBA-13 — Kompozycje systemu
- Format `.hstheme` i schematy kolorów zgodne z Plusem, więc motywy można przenosić.
- Dodatkowo na PC: wygląd ramek okien i tapety dla różnych proporcji ekranu.
- Na słabszych komputerach motyw bez rozmycia i przezroczystości.
- **Gotowe, gdy:** zmiana motywu od razu zmienia wszystkie otwarte okna i przetrwa restart.
