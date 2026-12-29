#![no_std]
#![no_main]

//! Desktop server (`svc.desktop`): shows the windows of all programs, and passes keyboard and
//! pointer events on to them.

mod dock;
mod guard;
mod notify;
mod pictures;
mod queue;
mod screen;
mod shell;
mod tray;
mod window;

use core::fmt::Write as _;

use dock::{Dock, Item, Moving, Owner};
use guard::Guard;
use libdelta::delta_abi::power::{BrightnessPacket, MSG_POWER_BRIGHTNESS, MSG_POWER_STATUS};
use libdelta::delta_abi::{
    APP_NAME, AudioPacket, CLIP_DRAGGED, CLIPBOARD_SIZE, DESKTOP_ALPHA, DESKTOP_ASKS_CLOSE,
    DESKTOP_BACKGROUND, DESKTOP_BORDERLESS, DESKTOP_GAME_MODE, DESKTOP_GRAPHICS_HOST,
    DESKTOP_GUARDIAN, DESKTOP_HIDDEN, DESKTOP_HOLD_BOTTOM, DESKTOP_HOLD_LEFT, DESKTOP_HOLD_RIGHT,
    DESKTOP_LINUX, DESKTOP_ON_TOP, DESKTOP_POLL_ALL, DESKTOP_POLL_HAND, DESKTOP_POLL_HOVER,
    DESKTOP_POLL_LOCK, DESKTOP_POLL_MEDIA, DESKTOP_POLL_RAW, DESKTOP_POLL_TEXT, DESKTOP_POLL_WAIT,
    DESKTOP_POPUP, DESKTOP_PRESENT_LATER, DESKTOP_RESIZABLE, DesktopPacket, ICON_OF_PROGRAM,
    ICON_OF_WINDOW, IpcMessage, KILLED_EXIT_CODE, KbdPacket, KeyCode, LAUNCH_COPY, LAUNCH_ERROR,
    LAUNCH_FACE, LAUNCH_FOLDER, LAUNCH_FONT, LAUNCH_INFO, LAUNCH_NOTICE, LAUNCH_PACKAGE,
    LAUNCH_PICTURE, LAUNCH_PROGRAM, LAUNCH_SOUND, LAUNCH_TEXT, LAUNCH_WALLPAPER, LAUNCH_WARNING,
    MSG_AUDIO_STATUS, MSG_DESKTOP_ACK, MSG_DESKTOP_CLIP_GET, MSG_DESKTOP_CLIP_SET,
    MSG_DESKTOP_CONNECT, MSG_DESKTOP_DRAG, MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_GAME_STATE,
    MSG_DESKTOP_GRAPHICS, MSG_DESKTOP_ICON, MSG_DESKTOP_LAUNCH, MSG_DESKTOP_MINIMIZE,
    MSG_DESKTOP_MOVE, MSG_DESKTOP_NOTIFY, MSG_DESKTOP_POINTER, MSG_DESKTOP_POLL_KEY,
    MSG_DESKTOP_POWER, MSG_DESKTOP_PRESENT, MSG_DESKTOP_REFRESH_CFG, MSG_DESKTOP_SET_MENU,
    MSG_DESKTOP_SET_MODE, MSG_DESKTOP_START_STEP, MSG_DESKTOP_TRAY_POLL, MSG_DESKTOP_TRAY_REMOVE,
    MSG_DESKTOP_TRAY_SET, MSG_KBD_POINTER, MSG_KBD_READ, MSG_SOUND_SETTINGS, NOTIFY_ACTION,
    NOTIFY_MAX_ACTIONS, NOTIFY_MAX_TEXT, POINTER_ABS_MAX, POINTER_FLAG_ABSOLUTE,
    POINTER_FLAG_REPORT, POINTER_FLAG_TOUCHPAD, POINTER_IMAGE_SIZE, POINTER_LOOK_ACROSS,
    POINTER_LOOK_ARROW, POINTER_LOOK_DOWN, POINTER_LOOK_FALLING, POINTER_LOOK_HAND,
    POINTER_LOOK_HIDDEN, POINTER_LOOK_IMAGE, POINTER_LOOK_MOVE, POINTER_LOOK_RISING,
    POINTER_LOOK_TEXT, POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN, PointerPacket, ProcessInfo, SVC_AUDIO,
    SVC_DESKTOP, SVC_HOST, SVC_KBD, SVC_POWER, SVC_SOUNDS, errno, pack_msg, pointer_btn,
    unpack_msg,
};
use libdelta::{
    Result, Shm, fs, port_call, port_create, port_recv_timeout, port_reply, port_send,
    power_button, power_off, println, reboot, service_lookup, service_register, spawn_elf_with,
    try_wait_pid, uptime_ms,
};
use libdelta_ui::client::{Pointer, pixels};
use libdelta_ui::host::{self, Host};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::motion::Motion;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{Rect, Text, accounts, linux, menu, settings, shadow, theme, wallpaper};
use notify::{Hit, NotifyStore};
use pictures::{Look, Pictures};
use queue::Event;
use screen::Screen;
use shell::{APPS, End, Glass, Pins, Shape, StartOrder, TOPBAR_HEIGHT, Tabs};
use tray::TrayStore;
use window::{Edge, MOTION_MS, Part, ProgramMenu, TITLE_HEIGHT, Window};

const MAX_WINDOWS: usize = 24;
/// Presses of the power button closer together than this count once.
const BUTTON_REPEAT_MS: u64 = 1500;
/// Time between pictures of animations in game mode.
const GAME_FRAME_MS: u64 = 50;
/// How long the last step of the start is shown at most.
const BOOT_MAX_MS: u64 = 10_000;
const MAX_CHILDREN: usize = 48;
/// [`Child::argument`] of the Wayland server.
const WAYLAND: &str = "wayland";
/// That of the program that reads the icons of other programs.
const ICONS: &str = "icons";
/// How often programs that ended are looked for.
const CLEANUP_MS: u64 = 500;
/// The sound has started after the first time, and is cut off after the second one.
const RESTART_MIN_MS: u64 = 1200;
const RESTART_MAX_MS: u64 = 20_000;
/// The device still plays what it already has after the last sound was mixed.
const SOUND_TAIL_MS: u64 = 400;
const DOUBLE_CLICK_MS: u64 = 450;
const MIN_WIDTH: i32 = 240;
const MIN_HEIGHT: i32 = 140;
/// Argument of the program that shows the icons behind all windows.
const HOME: &str = "desktop";
/// Argument of the program for the first start.
const SETUP: &str = "setup";
/// Argument of the program that shows the accounts to log in.
const LOGIN: &str = "login";
/// Argument of the same program while the user is logged out or the computer is switched off.
const FAREWELL: &str = "farewell";
/// After this time without its picture, only words are shown.
const FAREWELL_MS: u64 = 2500;
/// Shortest time for logging out.
const FAREWELL_MIN_MS: u64 = 1500;
/// Programs that change the whole system, which only administrators may start.
/// (`Packages` allows non-admins to install user-only packages into their own `/user/` folder.)
const FOR_ADMINS: [&str; 2] = ["Disks", "Update"];
/// How long programs may take to end when the user logs out.
const LOG_OUT_MS: u64 = 3000;
const TESTS_PROGRAM: &str = "/user/desktop/Tests.hsapp/exec";

/// Whether `autotest` was chosen in the boot menu (see `kernel/src/hardware.rs`).
fn autotest() -> bool {
    let mut buffer = [0; 512];
    let text = libdelta::hardware_text(&mut buffer).unwrap_or("");
    let options = text.lines().find_map(|line| line.strip_prefix("boot "));
    options.is_some_and(|options| options.split(' ').any(|o| o == "autotest"))
}

static TERMINAL: &[u8] = include_bytes!(env!("PROGRAM_TERMINAL"));
static SYSTEM: &[u8] = include_bytes!(env!("PROGRAM_SYSTEM"));
static SETUP_PROGRAM: &[u8] = include_bytes!(env!("PROGRAM_SETUP"));
static LOGIN_PROGRAM: &[u8] = include_bytes!(env!("PROGRAM_LOGIN"));
static FILES: &[u8] = include_bytes!(env!("PROGRAM_FILES"));
static SETTINGS: &[u8] = include_bytes!(env!("PROGRAM_SETTINGS"));
static SOUNDS: &[u8] = include_bytes!(env!("PROGRAM_SOUNDS"));
static HELP: &[u8] = include_bytes!(env!("PROGRAM_HELP"));
static CALCULATOR: &[u8] = include_bytes!(env!("PROGRAM_CALCULATOR"));
static PLAYER: &[u8] = include_bytes!(env!("PROGRAM_PLAYER"));
static MINES: &[u8] = include_bytes!(env!("PROGRAM_MINES"));
static PAINT: &[u8] = include_bytes!(env!("PROGRAM_PAINT"));
static NOTES: &[u8] = include_bytes!(env!("PROGRAM_NOTES"));
static DISKS: &[u8] = include_bytes!(env!("PROGRAM_DISKS"));
static TASKS: &[u8] = include_bytes!(env!("PROGRAM_TASKS"));
static NETWORK: &[u8] = include_bytes!(env!("PROGRAM_NETWORK"));
static FONTS: &[u8] = include_bytes!(env!("PROGRAM_FONTS"));
static UPDATE: &[u8] = include_bytes!(env!("PROGRAM_UPDATE"));
static PACKAGES: &[u8] = include_bytes!(env!("PROGRAM_PACKAGES"));
/// Only computers with 64 bits have it, so it is a file of the system.
const LINUX_TOOL: &str = "/system/bin/linux-tool";

/// How long a program may take until the screen says that it is starting, and when that ends if
/// there is no window: it may be one without windows.
const LAUNCH_HINT_MS: u64 = 350;
const LAUNCH_MOST_MS: u64 = 45_000;

/// The program that was started last and has no window yet.
#[derive(Clone, Copy)]
struct Launching {
    pid: usize,
    name: Text<32>,
    started: u64,
    /// Made for Linux, so its window comes from the Wayland server.
    linux: bool,
}

impl Launching {
    fn new(pid: usize, name: &str, linux: bool) -> Self {
        Self {
            pid,
            name: Text::from(name),
            started: uptime_ms(),
            linux,
        }
    }
}

/// Program started by the desktop.
#[derive(Clone, Copy)]
struct Child {
    pid: usize,
    /// Place in [`APPS`].
    app: Option<usize>,
    /// What it shall open, and the `LAUNCH_*` value.
    argument: Text<64>,
    kind: u64,
    /// User number of the account that started it, or 0.
    user: u32,
}

/// Entries of the ★ menu and of the one of Ctrl+Alt+Del.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    About,
    Settings,
    Help,
    Lock,
    Switch,
    LogOut,
    Tasks,
    Restart,
    Off,
    Cancel,
}

/// What the power button does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Lock,
    Off,
    Nothing,
}

/// How the account leaves the computer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaving {
    /// All its programs end.
    LogOut,
    /// Its programs go on. The login screen asks for its password.
    Lock,
    /// As above, but the login screen shows all accounts.
    Switch,
}

/// Open menu and its selected entry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    None,
    Start(usize),
    System(usize),
    /// One in the top bar, and the item.
    Bar(usize, usize),
    /// The one of a dock slot, and the item.
    Dock(usize, usize),
    /// The one of a thing in the system tray (owner PID), and the item.
    Tray(u64, usize),
    /// The one under the name of the program, and the item.
    App(usize),
    /// The one of Ctrl+Alt+Del, in the middle of the darkened screen, and the item.
    Security(usize),
    /// The panel with the notifications.
    Notices,
}

const MAX_LABELS: usize = 8;

/// Texts of a menu.
#[derive(Default)]
struct Labels([Text<40>; MAX_LABELS], usize);

impl Labels {
    fn add(&mut self, text: &str) {
        if let Some(place) = self.0.get_mut(self.1) {
            *place = Text::from(text);
            self.1 += 1;
        }
    }

    fn all(&self) -> [&str; MAX_LABELS] {
        core::array::from_fn(|i| &*self.0[i])
    }
}

/// Place, shape and look of the pointer.
type Drawn = (i32, i32, Shape, shell::Pointer);

/// What happens while the left button is held. Windows are known by their number, because another
/// one can open and become active in the meantime.
#[derive(Clone, Copy)]
enum Grab {
    None,
    /// Moves this window, held at this point.
    Move(u32, i32, i32),
    /// Moves an edge of this window. The pointer was here, and the picture there.
    Resize(u32, Edge, (i32, i32), Rect),
    /// This window gets the movements. The desktop with the icons has number 0.
    Content(u32),
    /// A file is dragged to a window.
    /// With the number of files.
    File(Text<64>, &'static Icon, u32),
    /// A Start menu tile is being dragged to reorder it (`from_index`, `press_x`, `press_y`).
    StartTile(usize, i32, i32),
}

/// Screen edge snap target previewed while dragging a resizable window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SnapZone {
    Left,
    Right,
    Maximize,
}

struct Desktop {
    screen: Screen,
    /// From the lowest to the top one.
    /// In their own memory, because they are too large for the stack.
    windows: &'static mut [Option<Window>; MAX_WINDOWS],
    last_number: u32,
    last_used: u32,
    /// Picture behind all windows, with the icons.
    home: Option<Window>,
    /// The question of Guardian, above everything.
    guard: Option<Guard>,
    /// The wallpaper, until the program that shows it is ready.
    painted: wallpaper::Painted,
    /// The icons get the keys, not the top window.
    home_active: bool,
    children: [Option<Child>; MAX_CHILDREN],
    running: bool,
    /// Step of the start that is shown until there is something else to see, and since when.
    boot: Option<(i32, u64)>,
    /// When the power button was pressed last.
    last_button: u64,
    /// Game mode (`game=1`): see [`settings::game_mode`].
    game: bool,
    /// Last applied effective Game Mode (either `game=1` or an active `DESKTOP_GAME_MODE` window).
    game_active: bool,
    /// User's preferred blur strength (`0..=100`), restored when Game Mode ends.
    blur_pref: usize,
    /// User's preferred live Start glass refresh (`start_glass != 0`), restored when Game Mode ends.
    start_glass_pref: bool,
    /// Recently launched program that has not opened a window yet: `(pid, name, started_ms)`.
    launching: Option<Launching>,
    /// The last picture of the circle that goes round meanwhile.
    launch_step: u64,
    /// Program of the window that got the last [`KeyCode::KeyDown`] or [`KeyCode::KeyUp`].
    raw_keys_owner: Option<u32>,
    /// Programs with several windows that wait for an event, and until when.
    readers: [Option<(IpcMessage, u64)>; 4],
    /// Numbered windows that were told that they have the keyboard, or have seen the pointer.
    told_focus: Option<u32>,
    told_pointer: Option<u32>,
    /// The window that was told last that its picture is on the screen.
    told_shown: u32,
    /// The program that changed the settings, which are read before the next picture.
    reload_for: Option<u64>,
    /// The warning about memory was shown.
    memory_warned: bool,
    /// When the user has chosen to restart or to switch off.
    end: Option<(End, u64)>,
    /// How the work ends once the user is logged out.
    ends: Option<End>,
    /// When a sound was heard last, while the work ends.
    last_sound: u64,
    /// First start: only its window can be used.
    setup: bool,
    /// Nobody is logged in, and the accounts are shown.
    login: bool,
    /// What the power button does.
    button: Button,
    /// The sound of the start was asked for. The login screen also does that.
    greeted: bool,
    /// The account that is logged in.
    session: Option<fs::Session>,
    /// How the account leaves the computer, and since when the programs are asked to end.
    leaving: Option<(Leaving, u64)>,
    /// The end is shown without the program for it, which did not come.
    plain: bool,
    /// Account whose password the login screen asks for first.
    waiting: Text<64>,
    /// There are other accounts to switch to.
    others: bool,
    /// User number of the account that has filled the clipboard.
    clip_user: u32,
    /// Whether the boot menu asked for the automatic tests, and whether they have started.
    autotest: Option<bool>,
    /// Independent system-tray applets registered by Ring-3 daemons/apps.
    tray: TrayStore,
    notifs: NotifyStore,
    /// User whose tray daemons have been spawned for the current login session.
    tray_user: Option<u32>,
    menu: Menu,
    /// When the menu was opened, while it appears.
    menu_start: Option<u64>,
    /// Time of the picture that is drawn.
    now: u64,
    /// For effects: as many pixels as the screen.
    scratch: Shm,
    /// The computer that runs this virtual machine helps to draw.
    host: Option<Host>,
    /// As large: pictures of windows that move, and what is below a menu that appears.
    flight: Shm,
    /// For the blurred background of title bars, and how much they are blurred.
    bars: Shm,
    bar_blur: usize,
    topbar_glass: Glass,
    dock_glass: Glass,
    /// Size of its icons.
    dock_icon: i32,
    /// The dock makes room for windows that fill the screen.
    dock_hides: bool,
    /// It was called back with the pointer.
    dock_called: bool,
    /// How it was drawn.
    dock: Dock,
    /// How it looks while it changes.
    moving: Moving,
    /// Programs that stay in it.
    pins: Pins,
    start_glass: Glass,
    /// Whether the blurred glass behind Start refreshes when things move below it.
    start_glass_live: bool,
    /// User's custom ordering of built-in Start tiles (`/user/config/start-order`).
    start_order: StartOrder,
    /// User-installed programs discovered in `/user/apps` (and `/user/<account>/apps`).
    user_apps: [shell::UserApp; shell::MAX_USER_APPS],
    user_app_count: usize,
    pictures: Pictures,
    /// What Start and its folder of Linux programs had when their icons were read.
    icons_known: [Option<u32>; 2],
    /// F2 opens the ★ menu. Otherwise programs get it.
    menu_key: bool,
    /// Of the mouse and of the touchpad.
    motion: [Motion; 2],
    /// Last position that a tablet has sent.
    last_place: Option<(i32, i32)>,
    /// Animations.
    effects: bool,
    look: shell::Pointer,
    /// The pointer on the screen: where, how it looks, and its area.
    shown: Option<(Drawn, Rect)>,
    /// What is below it. Programs may be drawing their pictures when it moves.
    under: Shm,
    /// The last pointer that a program has drawn.
    picture: shell::Picture,
    /// Position, once the pointer has moved.
    pointer: Option<(i32, i32)>,
    buttons: u8,
    /// What the mouse, the touchpad and the tablet each hold.
    held: [u8; 3],
    grab: Grab,
    /// Title button under the pointer.
    hovered: Option<(u32, Part)>,
    /// What the pointer looks like.
    /// Window whose title was clicked last, and when.
    title_click: (u32, u64),
    /// The clipboard, and the paths that are being dragged.
    clips: [(Shm, usize); 2],
    /// Dock slot under the pointer.
    slot: Option<usize>,
    /// Active snap-to-edge preview while dragging a resizable window.
    snap: Option<SnapZone>,
    /// Last cursor `(shape, look, hot_x, hot_y)` uploaded to the hardware cursor plane.
    hw_cursor_shape: Option<(Shape, shell::Pointer, i32, i32)>,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

/// Starts a program for the application `app`, by which the firewall knows it and everything that it
/// starts. A name that may have been cut off is none.
fn spawn(app: &str, name: &str, elf: &[u8], info: &[u8]) -> Result<usize> {
    libdelta::set_child_app(if app.len() < APP_NAME { app } else { "" })?;
    spawn_elf_with(name, elf, info)
}

/// Memory for windows or notifications, which is never freed. The stack has no room for them.
fn empty_places<T, const N: usize>() -> Result<&'static mut [Option<T>; N]> {
    const { assert!(align_of::<T>() <= 4096) };
    let pages = size_of::<[Option<T>; N]>().div_ceil(4096);
    let start = libdelta::vm_allocate(pages)?.cast::<Option<T>>();
    // SAFETY: the memory is new, large enough and starts at a page. All places are written first.
    unsafe {
        (0..N).for_each(|i| start.add(i).write(None));
        Ok(&mut *start.cast())
    }
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    service_register(SVC_DESKTOP, port)?;
    let screen = Screen::open()?;
    let area = screen.area;
    let mut desktop = Desktop {
        screen,
        windows: empty_places()?,
        last_number: 0,
        last_used: 0,
        home: None,
        guard: None,
        painted: wallpaper::Painted::default(),
        home_active: false,
        children: [None; MAX_CHILDREN],
        running: false,
        boot: Some((0, 0)),
        game: false,
        game_active: false,
        blur_pref: 30,
        start_glass_pref: true,
        launching: None,
        launch_step: 0,
        raw_keys_owner: None,
        readers: [None; 4],
        told_focus: None,
        told_pointer: None,
        told_shown: 0,
        last_button: 0,
        reload_for: None,
        memory_warned: false,
        end: None,
        ends: None,
        last_sound: 0,
        setup: false,
        login: false,
        button: Button::Lock,
        greeted: false,
        session: None,
        leaving: None,
        plain: false,
        waiting: Text::default(),
        others: false,
        clip_user: 0,
        autotest: autotest().then_some(false),
        tray: TrayStore::new(),
        notifs: NotifyStore::new()?,
        tray_user: None,
        menu: Menu::None,
        menu_start: None,
        now: 0,
        scratch: Shm::new((area.w * area.h * 4) as usize)?,
        host: None,
        flight: Shm::new((area.w * area.h * 4) as usize)?,
        bars: Shm::new((area.w * TITLE_HEIGHT * 2 * 4) as usize)?,
        bar_blur: 0,
        topbar_glass: Glass::new(shell::topbar_area(area))?,
        dock_glass: Glass::new(Rect::new(0, 0, area.w, 2 * settings::DOCK_ICON + 20))?,
        dock_icon: settings::DOCK_ICON,
        dock_hides: true,
        dock_called: false,
        dock: Dock::new(area, settings::DOCK_ICON, 0),
        moving: Moving::new(Dock::new(area, settings::DOCK_ICON, 0)),
        pins: Pins::new(""),
        start_glass: Glass::new(shell::start_max_area(area))?,
        start_glass_live: true,
        start_order: StartOrder::default(),
        user_apps: [shell::UserApp::default(); shell::MAX_USER_APPS],
        user_app_count: 0,
        pictures: Pictures::new(),
        icons_known: [None; 2],
        menu_key: true,
        motion: [false, true].map(|pad| Motion::new("", pad)),
        last_place: None,
        effects: true,
        look: shell::Pointer::NORMAL,
        shown: None,
        under: Shm::new(shell::Pointer::PIXELS * 4)?,
        picture: shell::Picture::new()?,
        pointer: None,
        buttons: 0,
        held: [0; 3],
        grab: Grab::None,
        hovered: None,
        title_click: (0, 0),
        clips: [
            (Shm::new(CLIPBOARD_SIZE)?, 0),
            (Shm::new(CLIPBOARD_SIZE)?, 0),
        ],
        slot: None,
        snap: None,
        hw_cursor_shape: None,
    };
    println!("[screen] Desktop with {}x{} pixels", area.w, area.h);
    desktop.screen.change(area);
    // `init` takes our first answer as a sign that the screen driver has its memory too.
    desktop.draw();
    let (mut last_frame, mut last_cleanup) = (0, 0);
    loop {
        // All that wait: showing a picture may take as long as the screen needs for one, and a
        // program that asks for several things must not wait that long for each of them.
        let begin = uptime_ms();
        for _ in 0..32 {
            let Ok(msg) = port_recv_timeout(port, 1) else {
                break;
            };
            desktop.request(&msg);
            if uptime_ms() > begin + 1 {
                break;
            }
        }
        // Several changes in a row are read once.
        if let Some(sender) = desktop.reload_for.take() {
            desktop.reload(sender);
        }
        let now = uptime_ms();
        if now == last_frame {
            continue;
        }
        last_frame = now;
        if let Some((end, start)) = desktop.end {
            let waited = now - start;
            if waited > FAREWELL_MS && !desktop.plain && !desktop.home_is(FAREWELL) {
                desktop.plain = true;
                desktop.screen.change(desktop.screen.area);
            }
            if sounds_play() {
                desktop.last_sound = now;
            }
            let silent = now - desktop.last_sound.max(start) > SOUND_TAIL_MS;
            if waited > RESTART_MAX_MS || (waited > RESTART_MIN_MS && silent) {
                desktop.finish(end);
            }
        } else if desktop.running {
            desktop.read_input();
            if power_button() {
                desktop.press_button();
            }
        }
        if now - last_cleanup >= CLEANUP_MS {
            last_cleanup = now;
            desktop.cleanup();
            desktop.finish_leaving(now);
            desktop.warn_of_memory();
        }
        let toasts = desktop.toasts();
        if desktop.notifs.expire(now) {
            desktop.screen.change_top(toasts);
        }
        desktop.animate(now);
        if host::changed() {
            desktop.screen.change(desktop.screen.area);
        }
        desktop.draw();
        let windows = desktop.windows.iter_mut().chain([&mut desktop.home]);
        let guard = desktop.guard.iter_mut().map(|guard| &mut guard.window);
        for window in windows.flatten().chain(guard) {
            window.answer_reader(now);
            if let Some(request) = window.presenter.take() {
                answer(&request, Ok(DesktopPacket::empty()));
            }
            window.shown |= core::mem::take(&mut window.tells);
        }
        desktop.serve_readers(now);
        desktop.tray.wake_expired(now);
    }
}

fn sounds_play() -> bool {
    let status = |port| port_call(port, &IpcMessage::new(MSG_AUDIO_STATUS));
    let reply = service_lookup(SVC_AUDIO).and_then(status);
    let packet = reply
        .ok()
        .and_then(|reply| unpack_msg::<AudioPacket>(&reply));
    packet.is_some_and(|packet| packet.playing != 0)
}

fn answer(request: &IpcMessage, result: Result<DesktopPacket>) {
    let packet = result.unwrap_or_else(|code| {
        let mut packet = DesktopPacket::empty();
        packet.status = code as i32;
        packet
    });
    let _ = port_reply(request, &pack_msg(MSG_DESKTOP_ACK, &packet));
}

impl Desktop {
    fn request(&mut self, msg: &IpcMessage) {
        let packet = unpack_msg::<DesktopPacket>(msg).unwrap_or(DesktopPacket::empty());
        let sender = msg.sender_pid;
        let clip = usize::from(msg.flags & CLIP_DRAGGED != 0);
        // Programs behind the login screen only wait for their account.
        let asks = matches!(
            msg.tag,
            MSG_DESKTOP_CLIP_SET
                | MSG_DESKTOP_CLIP_GET
                | MSG_DESKTOP_DRAG
                | MSG_DESKTOP_MOVE
                | MSG_DESKTOP_MINIMIZE
                | MSG_DESKTOP_LAUNCH
                | MSG_DESKTOP_POWER
                | MSG_DESKTOP_REFRESH_CFG
        );
        if asks && self.is_away(sender) {
            return answer(msg, Err(errno::EPERM));
        }
        let result = match msg.tag {
            MSG_POWER_STATUS => Ok(DesktopPacket::empty()),
            MSG_POWER_BRIGHTNESS => {
                let system = libdelta::process_user(sender as usize) == Ok(0);
                if let Some(now) = unpack_msg::<BrightnessPacket>(msg).filter(|_| system) {
                    let percent = u32::from(now.percent);
                    self.tray
                        .broadcast(Some(self.user()), KeyCode::Brightness, percent, 0);
                }
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_CONNECT if msg.flags & DESKTOP_GUARDIAN != 0 => {
                self.connect_guard(sender, &packet)
            }
            MSG_DESKTOP_PRESENT | MSG_DESKTOP_POLL_KEY | MSG_DESKTOP_EXIT_TO_SHELL
                if self.is_guard(sender) =>
            {
                return self.guard_request(msg, &packet);
            }
            MSG_DESKTOP_TRAY_SET => {
                let user = libdelta::process_user(sender as usize).unwrap_or(0);
                self.tray.set(sender, user, msg.flags, &packet).map(|()| {
                    self.screen.change(shell::topbar_area(self.screen.area));
                    DesktopPacket::empty()
                })
            }
            MSG_DESKTOP_TRAY_REMOVE => {
                if self.tray.hide(sender) {
                    if matches!(self.menu, Menu::Tray(pid, _) if pid == sender) {
                        self.set_menu(Menu::None);
                    }
                    self.screen.change(shell::topbar_area(self.screen.area));
                }
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_TRAY_POLL => {
                let user = libdelta::process_user(sender as usize).unwrap_or(0);
                self.tray.poll(sender, user, *msg, &packet, uptime_ms());
                return;
            }
            MSG_DESKTOP_GAME_STATE => {
                let game_win = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.visible() && w.game_mode);
                let mut flags = 0u64;
                if game_win.is_some() {
                    flags |= 1 | 2;
                }
                if self.game {
                    flags |= 1 | 4;
                }
                let title = game_win.map_or("", Window::program_name);
                let mut reply = DesktopPacket::with_text(title.as_bytes());
                reply.arg = flags;
                Ok(reply)
            }
            MSG_DESKTOP_GRAPHICS => {
                let mut reply = DesktopPacket::empty();
                if host::active() {
                    reply.arg = DESKTOP_GRAPHICS_HOST;
                }
                Ok(reply)
            }
            MSG_DESKTOP_NOTIFY => {
                if let Ok(shm) = Shm::open(packet.shm_id as usize) {
                    let len = (packet.width as usize).min(shm.len()).min(NOTIFY_MAX_TEXT);
                    let raw = core::str::from_utf8(&shm[..len]).unwrap_or("");
                    let (title, mut body) = raw.split_once('\n').unwrap_or((raw, ""));
                    let mut actions = [""; NOTIFY_MAX_ACTIONS];
                    let count = (packet.height as usize).min(NOTIFY_MAX_ACTIONS);
                    for action in actions[..count].iter_mut().rev() {
                        (body, *action) = body.rsplit_once('\n').unwrap_or((body, ""));
                    }
                    let message = notify::Message {
                        pid: sender,
                        user: libdelta::process_user(sender as usize).unwrap_or(0),
                        title,
                        body,
                        actions,
                        kind: msg.flags,
                        timeout_ms: packet.arg,
                    };
                    let (user, open) = (self.user(), self.menu == Menu::Notices);
                    self.change_notices(|n| n.push(&message, user, open, uptime_ms()));
                }
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_CONNECT
                if packet.key_ch > 0 && packet.shm_id == 0 && {
                    let mut windows = self.windows.iter().flatten();
                    windows.any(|w| w.is((sender, packet.key_ch)))
                } =>
            {
                self.rename((sender, packet.key_ch), &packet);
                self.connect(sender, msg.flags, &packet)
            }
            MSG_DESKTOP_CONNECT => self.connect(sender, msg.flags, &packet),
            MSG_DESKTOP_PRESENT if self.hidden(sender, &packet) => {
                let mut reply = DesktopPacket::empty();
                reply.arg = DESKTOP_HIDDEN;
                Ok(reply)
            }
            MSG_DESKTOP_POLL_KEY if msg.flags & DESKTOP_POLL_ALL != 0 => {
                let until = uptime_ms() + packet.arg;
                let same = |r: &Option<(IpcMessage, u64)>| {
                    r.is_none_or(|(old, _)| old.sender_pid == sender)
                };
                match self.readers.iter_mut().find(|r| same(r)) {
                    Some(place) => {
                        *place = Some((*msg, until));
                        return;
                    }
                    None => Err(errno::EAGAIN),
                }
            }
            MSG_DESKTOP_PRESENT | MSG_DESKTOP_POLL_KEY => {
                let screen = &mut self.screen;
                let mut windows = self.windows.iter_mut().chain([&mut self.home]).flatten();
                match windows.find(|w| w.is((sender, packet.key_ch))) {
                    Some(window) if msg.tag == MSG_DESKTOP_PRESENT => {
                        let old = window.covered();
                        if window.take_next() {
                            screen.change(old.union(window.covered()));
                        }
                        let Rect { x, y, w, h } = window.content;
                        let whole = !core::mem::replace(&mut window.ready, true);
                        let menu = window.parent.is_some();
                        if whole && window.number > 0 && !window.away && !menu {
                            window.motion = Some(window::Motion::new(uptime_ms(), false, None));
                            sound::play(Sound::Open);
                        }
                        let changed = match packet.damage() {
                            Some((left, top, width, height)) if !whole => {
                                let [left, top, width, height] =
                                    [left, top, width, height].map(|v| v.min(1 << 16) as i32);
                                Rect::new(x + left, y + top, width, height)
                                    .intersect(Rect::new(x, y, w, h))
                            }
                            _ => Rect::new(x, y, w, h),
                        };
                        if whole && menu {
                            screen.change(window.covered());
                        } else if whole {
                            self.boot = None;
                            screen.change(screen.area);
                        } else if window.visible() {
                            screen.change(changed);
                        }
                        if msg.flags & DESKTOP_PRESENT_LATER == 0 {
                            window.presenter = Some(*msg);
                            return;
                        }
                        window.tells = true;
                        Ok(DesktopPacket::empty())
                    }
                    Some(window) => {
                        let wait = if msg.flags & DESKTOP_POLL_WAIT != 0 {
                            packet.arg
                        } else {
                            0
                        };
                        window.hovers = msg.flags & DESKTOP_POLL_HOVER != 0;
                        window.pointer_locked = msg.flags & DESKTOP_POLL_LOCK != 0;
                        window.raw_keys = msg.flags & DESKTOP_POLL_RAW != 0;
                        window.media_keys = msg.flags & DESKTOP_POLL_MEDIA != 0;
                        window.pointer = Shape::Program(match msg.flags {
                            flags if flags & DESKTOP_POLL_TEXT != 0 => Pointer::Text,
                            flags => Pointer::hand(flags & DESKTOP_POLL_HAND != 0),
                        });
                        let now = uptime_ms();
                        window.read(*msg, now + wait);
                        return window.answer_reader(now);
                    }
                    None => Err(errno::ENOENT),
                }
            }
            MSG_DESKTOP_SET_MENU => {
                let mut windows = self.windows.iter_mut().chain([&mut self.home]).flatten();
                let window = windows.find(|w| w.is((sender, packet.key_ch)));
                let bar = shell::topbar_area(self.screen.area);
                self.screen.change(bar);
                window.ok_or(errno::ENOENT).map(|window| {
                    window.set_menu(&packet);
                    DesktopPacket::empty()
                })
            }
            MSG_DESKTOP_CLIP_SET => self.copy(clip, &packet),
            MSG_DESKTOP_CLIP_GET => {
                let (text, len) = &self.clips[clip];
                let text = &text[..*len];
                let part = text.get(packet.arg as usize..).unwrap_or(&[]);
                let mut reply = DesktopPacket::with_text(part);
                reply.width = text.len() as u32;
                Ok(reply)
            }
            MSG_DESKTOP_DRAG => self.drag_file(sender, &packet),
            MSG_DESKTOP_MOVE => self.hold((sender, packet.key_ch), msg.flags),
            MSG_DESKTOP_MINIMIZE => {
                let owner = (sender, packet.key_ch);
                let find = |w: &Option<Window>| {
                    w.as_ref()
                        .is_some_and(|w| w.is(owner) && w.visible() && w.parent.is_none())
                };
                if let Some(index) = self.windows.iter().position(find) {
                    self.minimize(index);
                }
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_POINTER => self.set_pointer((sender, packet.key_ch), &packet),
            MSG_DESKTOP_ICON => self.set_icon((sender, packet.key_ch), &packet),
            MSG_DESKTOP_EXIT_TO_SHELL => {
                match packet.key_ch {
                    0 => self.close_all_of(sender),
                    sub => self.close_one((sender, sub)),
                }
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_LAUNCH => {
                let text = packet.text_str();
                let started = match packet.arg & 0xFFFF_FFFF {
                    // `Name:argument` starts a program for something, like a graph of Tasks.
                    0 => {
                        let (name, argument) = text.split_once(':').unwrap_or((text, ""));
                        self.launch(name, argument)
                    }
                    LAUNCH_FOLDER => self.launch("Files", text),
                    LAUNCH_INFO..=LAUNCH_NOTICE | LAUNCH_COPY | LAUNCH_WALLPAPER | LAUNCH_FACE => {
                        self.message(packet.arg, text)
                    }
                    LAUNCH_TEXT => self.launch("Notes", text),
                    LAUNCH_PROGRAM => self.launch("Terminal", text),
                    LAUNCH_SOUND => self.launch("Player", text),
                    LAUNCH_PICTURE => self.launch("Paint", text),
                    LAUNCH_FONT => self.launch("Fonts", text),
                    LAUNCH_PACKAGE => self.launch("Packages", text),
                    _ => Err(errno::EINVAL),
                };
                started.map(|()| DesktopPacket::empty())
            }
            MSG_DESKTOP_POWER => match packet.arg as usize {
                POWER_CMD_REBOOT => {
                    self.end(End::Restart);
                    Ok(DesktopPacket::empty())
                }
                POWER_CMD_SHUTDOWN => {
                    self.end(End::Off);
                    Ok(DesktopPacket::empty())
                }
                _ => Err(errno::EINVAL),
            },
            MSG_DESKTOP_START_STEP if !self.running => {
                // The language is known as soon as the disks are.
                if packet.arg > 1 {
                    settings::load();
                }
                self.boot = Some((packet.arg as i32, uptime_ms()));
                self.screen.change(shell::boot_area(self.screen.area));
                Ok(DesktopPacket::empty())
            }
            MSG_DESKTOP_SET_MODE => self.set_mode(sender, &packet),
            MSG_DESKTOP_REFRESH_CFG => {
                // The program that changed the settings goes on at once, and the screen reads
                // them before the next picture.
                self.reload_for = Some(sender);
                Ok(DesktopPacket::empty())
            }
            _ => Err(errno::ENOSYS),
        };
        answer(msg, result);
    }

    /// Place of the notifications in the corner.
    fn toasts(&self) -> Rect {
        self.notifs.bounds(self.screen.area, self.user())
    }

    /// Changes the notifications, and draws the corner, the bell and the open panel again.
    fn change_notices<T>(&mut self, change: impl FnOnce(&mut NotifyStore) -> T) -> T {
        let places = |desktop: &Self| {
            let panel = match desktop.menu {
                Menu::Notices => desktop.menu_cover(Menu::Notices),
                _ => Rect::new(0, 0, 0, 0),
            };
            [desktop.toasts(), panel]
        };
        let old = places(self);
        let result = change(&mut self.notifs);
        for area in old.into_iter().chain(places(self)) {
            self.screen.change_top(area);
        }
        self.screen.change_top(notify::bell_area(self.screen.area));
        result
    }

    /// Does what was pressed in a notification of the corner or of the panel.
    fn press_notice(&mut self, hit: Hit, in_panel: bool) {
        let user = self.user();
        match hit {
            Hit::Action(id, action) => {
                if let Some(pid) = self.change_notices(|n| n.remove(id)) {
                    let ch = NOTIFY_ACTION;
                    self.tray.send(pid, KeyCode::MenuAction, ch, action as u64);
                }
                if in_panel {
                    self.set_menu(Menu::None);
                }
            }
            Hit::Close(id) if in_panel => {
                self.change_notices(|n| n.remove(id));
            }
            Hit::Card(_) if in_panel => {}
            Hit::Close(id) | Hit::Card(id) => self.change_notices(|n| n.hide(id)),
            Hit::Clear => self.change_notices(|n| n.clear(user)),
        }
    }

    /// Opens or closes the panel with the notifications.
    fn toggle_notices(&mut self) {
        if self.menu == Menu::Notices {
            return self.set_menu(Menu::None);
        }
        self.set_menu(Menu::Notices);
        let user = self.user();
        self.change_notices(|n| n.seen(user));
    }

    /// User number of the account that uses the computer, or 0.
    fn user(&self) -> u32 {
        self.session.map_or(0, |session| session.user)
    }

    /// Whether a program belongs to an account that does not use the computer now.
    fn is_away(&self, pid: u64) -> bool {
        let user = libdelta::process_user(pid as usize).unwrap_or(u32::MAX);
        user != 0 && user != self.user()
    }

    /// Reads the settings again, and shows the first start, the accounts or the icons.
    fn reload(&mut self, sender: u64) {
        if !core::mem::replace(&mut self.running, true) {
            self.open("Sounds");
        }
        if let Ok(port) = service_lookup(SVC_SOUNDS) {
            let _ = port_send(port, &IpcMessage::new(MSG_SOUND_SETTINGS));
        }
        let settings = settings::load();
        self.menu_key = settings::menu_key(&settings);
        self.motion = [false, true].map(|pad| Motion::new(&settings, pad));
        let old_rooms = [false, true].map(|b| self.full_room(b));
        self.pins = Pins::new(&settings);
        self.dock_icon = settings::dock_icon(&settings);
        self.dock_hides = settings::get(&settings, "dock_hide") != Some("0");
        window::set_glassy(theme::aurora());
        let new_rooms = [false, true].map(|b| self.full_room(b));
        let windows = self.windows.iter_mut().flatten();
        for window in windows.filter(|window| !window.away) {
            let [old, new] = [old_rooms, new_rooms].map(|r| r[usize::from(window.borderless)]);
            if window.content == old && old != new {
                window.refill(new);
            }
        }
        self.effects = settings::get(&settings, "effects") != Some("0");
        self.button = match settings::get(&settings, "power_button") {
            Some("off") => Button::Off,
            Some("none") => Button::Nothing,
            _ => Button::Lock,
        };
        let blur = settings::get(&settings, "blur").and_then(|blur| blur.parse().ok());
        self.game = settings::game_mode(&settings);
        self.blur_pref = blur.unwrap_or(30).min(100);
        self.start_glass_pref = settings::get(&settings, "start_glass") != Some("0");
        self.game_active = self.in_game_mode();
        self.start_glass_live = !self.game_active && self.start_glass_pref;
        let cols = settings::get(&settings, "start_cols")
            .and_then(|v| v.parse().ok())
            .unwrap_or(shell::START_COLUMNS);
        let rows = settings::get(&settings, "start_rows")
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        shell::set_start_grid(cols, rows);
        self.start_order = StartOrder::load();
        let blur = if self.game_active { 0 } else { self.blur_pref };
        self.topbar_glass.set_blur(blur);
        self.dock_glass.set_blur(blur);
        self.start_glass.set_blur(blur);
        self.topbar_glass.forget();
        self.dock_glass.forget();
        self.start_glass.forget();
        self.bar_blur = shell::blur_pixels(blur).min(window::MAX_BLUR);
        let finished = self.child(sender).is_some_and(|c| &*c.argument == SETUP);
        self.session = fs::session();
        // Programs started from now on work for the account, which the file server checks.
        if let Err(code) = libdelta::set_child_user(self.session.map_or(0, |s| s.user)) {
            println!("[screen] Programs cannot get the account: error {code}");
        }
        let user = self.user();
        if user != 0 {
            self.waiting = Text::default();
            // What one person has copied is not for the next one.
            if core::mem::replace(&mut self.clip_user, user) != user {
                self.clips.iter_mut().for_each(|clip| clip.1 = 0);
                self.pictures.forget_programs();
                self.icons_known = [None; 2];
                self.clean_temporary(user);
            }
        }
        for i in 0..MAX_WINDOWS {
            let Some(pid) = self.windows[i].as_ref().map(|window| window.pid) else {
                continue;
            };
            let away = self.is_away(pid);
            if let Some(window) = &mut self.windows[i] {
                window.away = away;
            }
        }
        let accounts = count_accounts() > 0;
        // Without a place for the settings, the questions would come back every time.
        // Systems from before the accounts are asked for the first one.
        self.setup = !finished
            && (settings::get(&settings, "setup_done") != Some("1")
                || (!accounts && self.session.is_none()))
            && fs::stat("/user").is_ok()
            && self.autotest.is_none();
        self.login = !self.setup && accounts && self.session.is_none() && self.autotest.is_none();
        // The login screen looks like the account that was used last: the same picture and
        // place, and the same pointer.
        let own = match self.login {
            true => accounts::login_settings(&self.waiting),
            false => settings,
        };
        if self.login {
            wallpaper::use_picture(wallpaper::Picture::of_login(&own));
        }
        self.look = shell::Pointer::new(&own);
        let way = |key| settings::get(&own, key).and_then(|way| way.parse::<i16>().ok());
        let [right, down] = ["screen_x", "screen_y"].map(|key| way(key).unwrap_or(0).into());
        self.screen.set_position(right, down);
        for window in self.windows.iter_mut().chain([&mut self.home]).flatten() {
            window.send(Event::key(KeyCode::Settings, 0));
        }
        self.tray
            .broadcast(Some(self.user()), KeyCode::Settings, 0, 0);
        self.start_home();
        self.screen.change(self.screen.area);
    }

    /// Takes a part of the new text for the clipboard.
    fn copy(&mut self, clip: usize, part: &DesktopPacket) -> Result<DesktopPacket> {
        let (start, total) = (part.arg as usize, part.width as usize);
        let bytes = &part.text[..usize::from(part.text_len).min(64)];
        let end = start.saturating_add(bytes.len());
        if total > CLIPBOARD_SIZE || end > total {
            return Err(errno::ENOMEM);
        }
        self.clips[clip].0[start..end].copy_from_slice(bytes);
        self.clips[clip].1 = total;
        Ok(DesktopPacket::empty())
    }

    /// Changes the size of the screen, because the window of this virtual machine has another one.
    fn set_mode(&mut self, sender: u64, packet: &DesktopPacket) -> Result<DesktopPacket> {
        if libdelta::process_user(sender as usize) != Ok(0) {
            return Err(errno::EPERM);
        }
        let width = (packet.width.clamp(1024, 3840) & !7) as i32;
        let height = packet.height.clamp(600, 2160) as i32;
        let port = service_lookup(SVC_HOST)?;
        // It uses the old memory.
        self.host = None;
        let mut reply = DesktopPacket::empty();
        // First, so that the old pointer leaves the picture.
        let drawn = self.shown.take().map(|shown| shown.1);
        if let Some(area) = drawn {
            self.screen.change(area);
        }
        reply.shm_id = self.screen.use_host_pointer(port)? as u64;
        self.hw_cursor_shape = None;
        let locked = self.pointer_locked();
        self.screen.hide_cursor(locked);
        if (width, height) != (self.screen.area.w, self.screen.area.h)
            && let Err(code) = self.set_size(width, height)
        {
            println!("[screen] The size stays: error {code}");
        }
        let pictures = [
            self.screen.frame(),
            &self.flight,
            &self.bars,
            self.topbar_glass.memory(),
            self.dock_glass.memory(),
            self.start_glass.memory(),
        ];
        // Without it, the processor draws.
        self.host = Host::new(port, &pictures).ok();
        self.screen.change(self.screen.area);
        Ok(reply)
    }

    fn set_size(&mut self, width: i32, height: i32) -> Result<()> {
        let area = Rect::new(0, 0, width, height);
        let bytes = (width * height * 4) as usize;
        // All memory first: without it, everything stays as it was.
        let (scratch, flight) = (Shm::new(bytes)?, Shm::new(bytes)?);
        let bars = Shm::new((width * TITLE_HEIGHT * 2 * 4) as usize)?;
        let mut glasses = [
            Glass::new(shell::topbar_area(area))?,
            Glass::new(Rect::new(0, 0, width, 2 * settings::DOCK_ICON + 20))?,
            Glass::new(shell::start_max_area(area))?,
        ];
        self.set_menu(Menu::None);
        (self.grab, self.snap, self.hovered) = (Grab::None, None, None);
        let full = [false, true].map(|borderless| self.full_room(borderless));
        self.screen.set_size(width, height)?;

        (self.scratch, self.flight, self.bars) = (scratch, flight, bars);
        let old = [&self.topbar_glass, &self.dock_glass, &self.start_glass];
        for (new, old) in glasses.iter_mut().zip(old) {
            new.blur = old.blur;
        }
        [self.topbar_glass, self.dock_glass, self.start_glass] = glasses;
        self.dock = self.dock_now();
        self.last_place = None;
        self.pointer = self
            .pointer
            .map(|(x, y)| (x.min(width - 1), y.min(height - 1)));
        if let Some(home) = &mut self.home {
            home.start_resize(false);
            home.resize(width, height);
        }
        let room = [false, true].map(|borderless| self.room(borderless));
        let new_full = [false, true].map(|borderless| self.full_room(borderless));
        for window in self.windows.iter_mut().flatten() {
            let kind = usize::from(window.borderless);
            if window.content == full[kind] {
                window.refill(new_full[kind]);
            } else {
                window.fit(room[kind], self.setup);
            }
        }
        self.center_guard();
        println!("[screen] Desktop with {width}x{height} pixels");
        Ok(())
    }

    /// Where new windows are.
    fn room(&self, borderless: bool) -> Rect {
        let screen = self.screen.area;
        let (title, border) = if borderless {
            (0, 0)
        } else {
            (TITLE_HEIGHT, window::border())
        };
        let top = TOPBAR_HEIGHT + title;
        Rect::new(
            border,
            top,
            screen.w - 2 * border,
            screen.h - top - self.dock_now().space() - border,
        )
    }

    /// Where windows are that fill the screen.
    fn full_room(&self, borderless: bool) -> Rect {
        let mut room = self.room(borderless);
        if self.dock_hides {
            room.h = self.screen.area.h - room.y - room.x;
        }
        room
    }

    /// How the dock must look now.
    fn dock_now(&self) -> Dock {
        let count = self.pins.list().len() + self.other(0).0;
        Dock::new(self.screen.area, self.dock_icon, count)
    }

    /// Whether a window needs the place of the dock.
    fn dock_hidden(&self) -> bool {
        let mut windows = self.windows.iter().flatten();
        let fills = |w: &Window| w.visible() && w.content == self.full_room(w.borderless);
        self.dock_hides && !self.dock_called && windows.any(fills)
    }

    /// The first request tells the size of a window, and the second one brings its picture.
    fn connect(&mut self, pid: u64, flags: u32, request: &DesktopPacket) -> Result<DesktopPacket> {
        let owner = (pid, request.key_ch);
        let screen = self.screen.area;
        let child = self.child(pid);
        let argument = child.map_or(Text::default(), |c| c.argument);
        let kind = child.map_or(0, |c| c.kind);
        let background = flags & DESKTOP_BACKGROUND != 0;
        if background && ![HOME, LOGIN, FAREWELL].contains(&&*argument) {
            return Err(errno::EPERM);
        }
        if flags & DESKTOP_POPUP != 0 {
            return self.connect_popup(owner, flags, request);
        }
        // The user may have changed what the program has asked for.
        let known = self.windows.iter().flatten().find(|w| w.is(owner));
        let changed = flags ^ known.map_or(0, |w| w.flags);
        let wanted = flags & DESKTOP_BORDERLESS != 0;
        let borderless = match known {
            Some(window) if changed & DESKTOP_BORDERLESS == 0 => window.borderless,
            _ => wanted,
        };
        let room = match known {
            _ if background => screen,
            Some(_) => self.full_room(borderless),
            None => self.room(borderless),
        };
        let argument = match &*argument {
            LOGIN => self.waiting,
            _ => argument,
        };
        let mut reply = DesktopPacket::with_text(argument.as_bytes());
        reply.arg = kind;
        let fit = |wanted: u32, most: i32| match wanted {
            0 => most,
            wanted => wanted.min(most as u32) as i32,
        };
        let (w, h) = (fit(request.width, room.w), fit(request.height, room.h));
        (reply.width, reply.height) = (w as u32, h as u32);
        if request.shm_id == 0 {
            return Ok(reply);
        }
        let frame = Shm::open(request.shm_id as usize)?;
        if frame.len() < (w * h * 4) as usize {
            return Err(errno::EINVAL);
        }
        let room = if background {
            screen
        } else {
            self.room(borderless)
        };
        let find = |w: &Option<Window>| w.as_ref().is_some_and(|w| w.is(owner));
        if let Some(index) = self.windows.iter().position(find).filter(|_| !background)
            && let Some(window) = &mut self.windows[index]
        {
            window.set_next(frame, (w, h), room, borderless);
            window.alpha = flags & DESKTOP_ALPHA != 0;
            window.flags = flags;
            if owner.1 > 0 {
                window.resizable = flags & DESKTOP_RESIZABLE != 0;
            }
            if changed & DESKTOP_ON_TOP != 0 {
                window.on_top = flags & DESKTOP_ON_TOP != 0;
                self.arrange(index);
            }
            return Ok(reply);
        }
        if background
            && let Some(home) = self.home.as_mut()
            && home.pid == pid
            && home.ready
        {
            home.set_next(frame, (w, h), room, home.borderless);
            home.flags = flags;
            return Ok(reply);
        }
        if owner.1 == 0 {
            self.remove(pid);
        }
        if background {
            // The icons of an account that is logged out give way to the farewell.
            if let Some(home) = self.home.as_ref().filter(|home| home.closing) {
                let _ = libdelta::end_process(home.pid as usize);
            }
            self.home = Some(Window::new(pid, 0, request, frame, screen));
            return Ok(reply);
        }
        let away = self.is_away(pid);
        self.home_active &= away;
        self.last_number += 1;
        self.last_used += 1;
        let free = self.windows.iter().position(Option::is_none);
        let free = free.ok_or(errno::ENOMEM)?;
        // New windows do not hide each other completely.
        let shift = match self.setup {
            true => 0,
            false => (self.last_number as i32 % 6 - 3) * 22,
        };
        let place = |start: i32, room: i32, size: i32| {
            start + ((room - size) / 2 + shift).clamp(0, (room - size).max(0))
        };
        let content = Rect::new(place(room.x, room.w, w), place(room.y, room.h, h), w, h);
        let mut window = Window::new(pid, self.last_number, request, frame, content);
        window.resizable = flags & DESKTOP_RESIZABLE != 0;
        window.on_top = flags & DESKTOP_ON_TOP != 0;
        window.borderless = borderless;
        window.alpha = flags & DESKTOP_ALPHA != 0;
        window.game_mode = flags & DESKTOP_GAME_MODE != 0;
        window.flags = flags;
        window.used = self.last_used;
        window.away = away;
        self.windows[free] = Some(window);
        // Windows of programs for Linux come from the Wayland server.
        let linux = flags & DESKTOP_LINUX != 0;
        let awaited = |l: &Launching| l.pid as u64 == pid || (l.linux && linux);
        if self.launching.as_ref().is_some_and(awaited) {
            self.launching = None;
            self.screen.change(self.launch_hint_area());
        }
        self.sync_game_mode();
        self.arrange(free);
        Ok(reply)
    }

    /// Whether the menu of a program is at this place, which covers everything else.
    fn popup_at(&self, x: i32, y: i32) -> bool {
        let window = self.window_at(x, y).and_then(|i| self.windows[i].as_ref());
        self.menu == Menu::None && window.is_some_and(|w| w.parent.is_some())
    }

    /// A menu of a program: a window that belongs to another one, as [`DESKTOP_POPUP`] says.
    fn connect_popup(
        &mut self,
        owner: (u64, u8),
        flags: u32,
        request: &DesktopPacket,
    ) -> Result<DesktopPacket> {
        let room = self.screen.area;
        let mut windows = self.windows.iter().flatten();
        let parent = windows.find(|w| w.is((owner.0, request.reserved)) && w.visible());
        let parent = parent.filter(|_| owner.1 > 0 && owner.1 != request.reserved);
        let (number, place) = parent.map(|w| (w.number, w.content)).ok_or(errno::ENOENT)?;
        let mut reply = DesktopPacket::empty();
        if request.shm_id == 0 {
            (reply.width, reply.height) = (room.w as u32, room.h as u32);
            reply.set_pointer_xy((place.x - room.x) as u32, (place.y - room.y) as u32);
            return Ok(reply);
        }
        let most = |wanted: u32, most: i32| wanted.clamp(1, most as u32) as i32;
        let (w, h) = (most(request.width, room.w), most(request.height, room.h));
        (reply.width, reply.height) = (w as u32, h as u32);
        let frame = Shm::open(request.shm_id as usize)?;
        if frame.len() < (w * h * 4) as usize {
            return Err(errno::EINVAL);
        }
        let (x, y) = request.pointer_xy();
        let x = place
            .x
            .saturating_add(x as i32)
            .clamp(room.x, room.x + room.w - w);
        let y = place
            .y
            .saturating_add(y as i32)
            .clamp(room.y, room.y + room.h - h);
        if let Some(window) = self.windows.iter_mut().flatten().find(|w| w.is(owner)) {
            window.set_next(frame, (w, h), room, true);
            window.place_at(x, y);
            window.alpha = flags & DESKTOP_ALPHA != 0;
            window.flags = flags;
            return Ok(reply);
        }
        let free = self.windows.iter().position(Option::is_none);
        let free = free.ok_or(errno::ENOMEM)?;
        self.last_number += 1;
        let content = Rect::new(x, y, w, h);
        let mut window = Window::new(owner.0, self.last_number, request, frame, content);
        (window.parent, window.borderless) = (Some(number), true);
        window.alpha = flags & DESKTOP_ALPHA != 0;
        window.flags = flags;
        window.away = self.is_away(owner.0);
        self.windows[free] = Some(window);
        self.arrange_quietly(free);
        Ok(reply)
    }

    /// Whether one window covers a part of the desktop that has changed.
    fn hidden(&self, sender: u64, packet: &DesktopPacket) -> bool {
        let home = self.home.as_ref();
        let Some((x, y, w, h)) = packet.damage() else {
            return false;
        };
        if !home.is_some_and(|home| home.pid == sender && home.ready) {
            return false;
        }
        let [x, y, w, h] = [x, y, w, h].map(|v| v.min(1 << 16) as i32);
        let part = Rect::new(x, y, w, h);
        // Pause moving-wallpaper partial updates while dragging/resizing a window or Start tile,
        // animating a window open/close, or while the screen is locked. Never drop updates while
        // the user is interacting with the desktop itself (rubber-band selection, context menu,
        // icon drag, or full-screen desktop redraws).
        let window_busy = matches!(
            self.grab,
            Grab::Move(..) | Grab::Resize(..) | Grab::StartTile(..)
        ) || self.locked()
            || (self.in_game_mode() && !matches!(self.grab, Grab::Content(_)))
            || self.windows.iter().flatten().any(|w| w.motion.is_some());
        if window_busy && part != self.screen.area {
            return true;
        }
        let covers =
            |w: &Window| w.visible() && w.motion.is_none() && w.solid().intersect(part) == part;
        self.windows.iter().flatten().any(covers)
    }

    fn child(&self, pid: u64) -> Option<&Child> {
        let mut children = self.children.iter().flatten();
        children.find(|c| c.pid as u64 == pid)
    }

    /// Opens a small window. The file program has them.
    fn message(&mut self, kind: u64, text: &str) -> Result<()> {
        self.start("Files", text, kind)
    }

    fn launch(&mut self, name: &str, argument: &str) -> Result<()> {
        self.start(name, argument, 0)
    }

    fn start(&mut self, name: &str, argument: &str, kind: u64) -> Result<()> {
        let file;
        let program = match name {
            "Wayland" => return self.start_wayland(),
            "Terminal" => TERMINAL,
            "Notes" => NOTES,
            "Files" => FILES,
            "System" => SYSTEM,
            "Settings" => SETTINGS,
            "Help" => HELP,
            "Calculator" => CALCULATOR,
            "Player" => PLAYER,
            "Mines" => MINES,
            "Paint" => PAINT,
            "Sounds" => SOUNDS,
            "Disks" => DISKS,
            "Tasks" => TASKS,
            "Network" => NETWORK,
            "Fonts" => FONTS,
            "Update" => UPDATE,
            "Packages" => PACKAGES,
            "Linux" => {
                file = fs::read(LINUX_TOOL)?;
                &file
            }
            "Setup" => SETUP_PROGRAM,
            "Login" => LOGIN_PROGRAM,
            _ => return Err(errno::ENOENT),
        };
        if FOR_ADMINS.contains(&name) && self.session.is_some_and(|s| !s.admin) {
            let text = tr(
                "Only an administrator can do this.",
                "Tylko administrator może to zrobić.",
            );
            if kind == 0 {
                let _ = self.message(LAUNCH_WARNING, text);
            }
            return Err(errno::EPERM);
        }
        let user = self.user();
        let free = self.children.iter_mut().find(|c| c.is_none());
        let slot = free.ok_or(errno::ENOMEM)?;
        let pid = spawn(name, name, program, &[])?;
        *slot = Some(Child {
            pid,
            app: APPS.iter().position(|app| app.name == name),
            argument: Text::from(argument),
            kind,
            user,
        });
        if kind == 0
            && !matches!(name, "Setup" | "Login" | "Sounds")
            && !(name == "Files" && argument == "desktop")
        {
            self.launching = Some(Launching::new(pid, name, false));
        }
        Ok(())
    }

    /// The test program is on the desktop only on systems made with `TESTS=1`.
    fn start_tests(&mut self) -> Result<()> {
        let program = fs::read(TESTS_PROGRAM).or_else(|error| {
            // The first account got the desktop with the program.
            let file = fs::read(vfs_core::accounts::LIST)?;
            let text = core::str::from_utf8(&file).unwrap_or("");
            let mut found = Err(error);
            for account in vfs_core::accounts::all(text) {
                let mut path = Text::<64>::from("/user/");
                path.push_str(account.name);
                path.push_str(TESTS_PROGRAM.trim_start_matches("/user"));
                found = found.or_else(|_| fs::read(&path));
            }
            found
        })?;
        let free = self.children.iter_mut().find(|c| c.is_none());
        *free.ok_or(errno::ENOMEM)? = Some(Child {
            pid: spawn("Tests", "Tests", &program, &[])?,
            app: None,
            argument: Text::from("auto"),
            kind: 0,
            user: 0,
        });
        Ok(())
    }

    /// Starts the program for the first start, or the one behind all windows, unless it runs.
    fn start_home(&mut self) {
        if self.autotest == Some(false) {
            self.autotest = Some(true);
            if let Err(code) = self.start_tests() {
                println!("[screen] The automatic tests did not start: error {code}");
            }
        }
        if self.leaving.is_some() || self.end.is_some() {
            return;
        }
        let (name, argument) = match (self.setup, self.login) {
            (true, _) => ("Setup", SETUP),
            (false, true) => ("Login", LOGIN),
            (false, false) => ("Files", HOME),
        };
        // The program that showed the farewell shows the accounts now.
        if argument == LOGIN && self.turn_login(LOGIN, 0) {
            return;
        }
        let mut children = self.children.iter().flatten();
        if !children.any(|c| &*c.argument == argument)
            && let Err(code) = self.launch(name, argument)
        {
            println!("[screen] {name} did not start: error {code}");
        }
        if !self.setup && !self.login && self.tray_user != Some(self.user()) {
            self.tray_user = Some(self.user());
            self.start_tray_daemons();
        }
    }

    /// Removes what programs from Linux have left in `/tmp` (`/user/.tmp`), unless the account still
    /// works. BusyBox does that beside the start of the desktop.
    fn clean_temporary(&mut self, user: u32) {
        const BUSYBOX: &str = "/system/bin/busybox";
        const OLD: &str = "/user/.tmp-old";
        if self.children.iter().flatten().any(|c| c.user == user) {
            return;
        }
        // New programs get a new folder. If the last cleaning did not end, it goes on first.
        let _ = fs::rename("/user/.tmp", OLD);
        let free = self.children.iter_mut().find(|c| c.is_none());
        if let Some(free) = free.filter(|_| fs::stat(OLD).is_ok())
            && let Ok(elf) = fs::read(BUSYBOX)
            && let Ok(pid) = spawn(
                "clean",
                "busybox",
                &elf,
                b"busybox\0rm\0-rf\0/user/.tmp-old\0\0\0",
            )
        {
            *free = Some(Child {
                pid,
                app: None,
                argument: Text::from("clean"),
                kind: 0,
                user,
            });
        }
    }

    /// Spawns every ELF tray daemon found in `/system/tray`, `/user/tray`, and `/user/<account>/tray`.
    fn start_tray_daemons(&mut self) {
        let user = self.user();
        if self
            .children
            .iter()
            .flatten()
            .any(|c| &*c.argument == "tray" && c.user == user)
        {
            return;
        }
        let mut account_tray = Text::<64>::default();
        if let Some(session) = &self.session {
            account_tray.push_str("/user/");
            account_tray.push_str(session.name());
            account_tray.push_str("/tray");
        }
        for dir in ["/system/tray", "/user/tray", &*account_tray] {
            if dir.is_empty() {
                continue;
            }
            let Ok(list) = fs::list(dir) else {
                continue;
            };
            let text = core::str::from_utf8(&list).unwrap_or("");
            for line in text.lines() {
                let Some(rest) = line.strip_prefix("[FILE] ") else {
                    continue;
                };
                let name = rest.rsplit_once(" (").map_or(rest, |(name, _)| name);
                let mut path = Text::<96>::from(dir);
                path.push_str("/");
                path.push_str(name);
                let Ok(elf) = fs::read(&path) else {
                    continue;
                };
                if !elf.starts_with(b"\x7fELF") {
                    continue;
                }
                let app = self.app_name(&path);
                let Some(free) = self.children.iter_mut().find(|c| c.is_none()) else {
                    break;
                };
                match spawn(&app, name, &elf, &[]) {
                    Ok(pid) => {
                        *free = Some(Child {
                            pid,
                            app: None,
                            argument: Text::from("tray"),
                            kind: 0,
                            user,
                        });
                    }
                    Err(code) => println!("[screen] tray {name} did not start: error {code}"),
                }
            }
        }
    }

    /// Starts the server for programs that use Wayland, unless the account has one.
    fn start_wayland(&mut self) -> Result<()> {
        let user = self.user();
        let mut children = self.children.iter().flatten();
        if children.any(|c| &*c.argument == WAYLAND && c.user == user) {
            return Ok(());
        }
        // Its programs may have icons there.
        if self.icons_known[1].is_none() && linux::is_ready() {
            self.ask_icons(shell::Folder::Linux, 0);
        }
        let elf = fs::read("/system/bin/wayland")?;
        let free = self.children.iter_mut().find(|c| c.is_none());
        *free.ok_or(errno::ENOMEM)? = Some(Child {
            pid: spawn("Wayland", "wayland", &elf, &[])?,
            app: None,
            argument: Text::from(WAYLAND),
            kind: 0,
            user,
        });
        Ok(())
    }

    /// Whether the program with this argument is behind all windows, with a picture.
    fn home_is(&self, argument: &str) -> bool {
        let home = self.home.as_ref().filter(|home| home.ready);
        let child = home.and_then(|home| self.child(home.pid));
        child.is_some_and(|child| &*child.argument == argument)
    }

    /// Tells the login screen to show the accounts or the farewell from now on. Returns whether it
    /// is running.
    fn turn_login(&mut self, argument: &str, kind: u64) -> bool {
        // One that somebody has used to log in is about to end.
        let stays = |c: &&mut Child| {
            &*c.argument == FAREWELL || &*c.argument == LOGIN && self.session.is_none()
        };
        let Some(child) = self.children.iter_mut().flatten().find(stays) else {
            return false;
        };
        if &*child.argument != argument || child.kind != kind {
            (child.argument, child.kind) = (Text::from(argument), kind);
            let pid = child.pid as u64;
            if let Some(home) = self.home.as_mut().filter(|home| home.pid == pid) {
                home.send(Event::key(KeyCode::Settings, 0));
            }
        }
        true
    }

    /// Shows what happens now on the login screen.
    fn say_farewell(&mut self, end: Option<End>) {
        let kind = end.map_or(0, |end| end as u64);
        if self.turn_login(FAREWELL, kind) {
            return;
        }
        // Like the login screen, it does not belong to the account.
        let _ = libdelta::set_child_user(0);
        let started = self.start("Login", FAREWELL, kind);
        let _ = libdelta::set_child_user(self.user());
        if let Err(code) = started {
            println!("[screen] The farewell did not start: error {code}");
        }
        for child in self.children.iter_mut().flatten() {
            if &*child.argument == FAREWELL {
                child.user = 0;
            }
        }
    }

    fn remove_window(&mut self, index: usize) {
        let menu = self.windows[index].as_ref().filter(|w| w.parent.is_some());
        let menu = menu.map(Window::covered);
        let number = self.windows[index].take().map(|window| window.number);
        number
            .into_iter()
            .for_each(|n| self.pictures.forget_window(n));
        self.windows[index..].rotate_left(1);
        if number.is_some() && number == self.grabbed() {
            (self.grab, self.snap) = (Grab::None, None);
        }
        self.screen.change(menu.unwrap_or(self.screen.area));
    }

    /// A program has closed one of its windows, which now vanishes.
    fn close_one(&mut self, owner: (u64, u8)) {
        let mut windows = self.windows.iter_mut().flatten();
        if let Some(window) = windows.find(|w| w.is(owner)) {
            // The user may have closed it, and then it vanishes already.
            let closing = core::mem::replace(&mut window.closing, true);
            window.gone = true;
            if window.parent.is_some() {
                return self.screen.change(window.covered());
            }
            if window.ready && !window.away && !closing {
                window.motion = Some(window::Motion::new(uptime_ms(), true, None));
                sound::play(Sound::Close);
            }
            self.screen.change(self.screen.area);
        }
    }

    /// Another title for a window of a program that has several.
    fn rename(&mut self, owner: (u64, u8), request: &DesktopPacket) {
        let bar = shell::topbar_area(self.screen.area);
        let mut windows = self.windows.iter_mut().flatten();
        if let Some(window) = windows.find(|w| w.is(owner))
            && request.text_len > 0
        {
            window.set_title(request);
            if window.visible() {
                self.screen.change(window.outer());
                self.screen.change(bar);
            }
        }
    }

    /// Tells windows about the keyboard and the pointer, and gives programs with several windows
    /// their next events.
    fn serve_readers(&mut self, now: u64) {
        let free = !self.locked() && self.menu == Menu::None;
        let focus = self.focus().and_then(|i| self.windows[i].as_ref());
        let focus = focus.filter(|w| free && w.sub > 0).map(|w| w.number);
        let old = core::mem::replace(&mut self.told_focus, focus);
        if old != focus {
            self.tell(old, KeyCode::Focus, 0);
            self.tell(focus, KeyCode::Focus, 1);
        }
        let under = self.pointer.filter(|_| free).and_then(|(x, y)| {
            let window = self.windows[self.window_at(x, y)?].as_ref()?;
            let inside = window.part(x, y) == Some(Part::Content);
            let its = Some(self.root(window)) == focus;
            (inside && its).then_some(window.number)
        });
        // While a button is held, the movements go to the window where it was pressed.
        let under = match self.grab {
            Grab::Content(number) => Some(number),
            _ => under,
        };
        let old = core::mem::replace(&mut self.told_pointer, under);
        if old != under {
            self.tell(old, KeyCode::PointerLeave, 0);
        }
        for place in 0..self.readers.len() {
            let Some((request, until)) = self.readers[place] else {
                continue;
            };
            let its = |w: &&mut Window| w.pid == request.sender_pid && w.sub > 0 && !w.gone;
            let mut windows = self.windows.iter_mut().flatten().filter(its);
            let mut next = windows.find_map(|w| w.next_event());
            // A picture that is on the screen goes with it: neither waits behind the other, also
            // while the pointer moves all the time. Windows that always draw take turns.
            let last = self.told_shown;
            let windows = self.windows.iter_mut().flatten().filter(its);
            let turn = windows
                .filter(|w| w.shown)
                .min_by_key(|w| (w.number <= last, w.number));
            if let Some(window) = turn {
                self.told_shown = window.number;
                window.shown = false;
                next.get_or_insert(DesktopPacket::empty()).height = window.sub.into();
            }
            if next.is_some() || now >= until {
                self.readers[place] = None;
                answer(&request, Ok(next.unwrap_or(DesktopPacket::empty())));
            }
        }
    }

    fn tell(&mut self, number: Option<u32>, kind: KeyCode, ch: u8) {
        // Also minimized windows and those behind the lock screen, which have just lost the keyboard.
        let mut windows = self.windows.iter_mut().flatten();
        if let Some(window) = windows.find(|w| w.sub > 0 && Some(w.number) == number) {
            window.send(Event::key(kind, ch));
        }
    }

    /// A program needs none of its windows any more. They vanish as when the user closes them.
    fn close_all_of(&mut self, pid: u64) {
        let mut subs = [None; MAX_WINDOWS];
        let windows = self.windows.iter().flatten();
        let own = windows.filter(|w| w.pid == pid && !w.gone);
        for (place, window) in subs.iter_mut().zip(own) {
            *place = Some(window.sub);
        }
        for sub in subs.into_iter().flatten() {
            self.close_one((pid, sub));
        }
        self.remove_rest(pid);
    }

    fn remove(&mut self, pid: u64) {
        if self.is_guard(pid) {
            self.close_guard();
        }
        for index in (0..MAX_WINDOWS).rev() {
            if self.windows[index].as_ref().is_some_and(|w| w.pid == pid) {
                self.remove_window(index);
            }
        }
        self.remove_rest(pid);
    }

    /// What a program has besides windows.
    fn remove_rest(&mut self, pid: u64) {
        if self.home.as_ref().is_some_and(|home| home.pid == pid) {
            self.home = None;
            self.screen.change(self.screen.area);
        }
        self.change_notices(|n| n.forget_questions(pid));
        if self.tray.remove(pid) {
            if matches!(self.menu, Menu::Tray(t, _) if t == pid) {
                self.set_menu(Menu::None);
            }
            self.screen.change(shell::topbar_area(self.screen.area));
        }
    }

    /// Whether a window of this program is appearing or vanishing.
    fn moves(&self, pid: u64) -> bool {
        let mut windows = self.windows.iter().flatten();
        windows.any(|window| window.pid == pid && window.motion.is_some())
    }

    /// Whether Game Mode is active (either via `game=1` setting or a running `DESKTOP_GAME_MODE` window).
    fn in_game_mode(&self) -> bool {
        self.game
            || self
                .windows
                .iter()
                .flatten()
                .any(|w| w.visible() && w.game_mode)
    }

    /// Applies blur and live-glass changes whenever effective Game Mode transitions on or off.
    fn sync_game_mode(&mut self) {
        let active = self.in_game_mode();
        if active == self.game_active {
            return;
        }
        self.game_active = active;
        self.start_glass_live = !active && self.start_glass_pref;
        let blur = if active { 0 } else { self.blur_pref };
        self.topbar_glass.set_blur(blur);
        self.dock_glass.set_blur(blur);
        self.start_glass.set_blur(blur);
        self.topbar_glass.forget();
        self.dock_glass.forget();
        self.start_glass.forget();
        self.bar_blur = shell::blur_pixels(blur).min(window::MAX_BLUR);
        self.screen.change(self.screen.area);
    }

    fn launch_hint_area(&self) -> Rect {
        launch_hint_rect(self.screen.area)
    }

    /// Whether the focused window currently holds pointer lock (cursor hidden & centered).
    fn pointer_locked(&self) -> bool {
        !self.locked()
            && !self.is_guarded()
            && self.menu == Menu::None
            && self
                .focus()
                .and_then(|i| self.windows[i].as_ref())
                .is_some_and(|w| w.pointer_locked)
    }

    /// Draws the next pictures of everything that appears or vanishes.
    fn animate(&mut self, now: u64) {
        self.sync_game_mode();
        if let Some(Launching { pid, started, .. }) = self.launching {
            let elapsed = now.saturating_sub(started);
            let alive = self.children.iter().flatten().any(|c| c.pid == pid);
            if !alive || elapsed >= LAUNCH_MOST_MS {
                self.launching = None;
                self.screen.change(self.launch_hint_area());
            } else if elapsed >= LAUNCH_HINT_MS && elapsed / 60 != self.launch_step {
                self.launch_step = elapsed / 60;
                self.screen.change(self.launch_hint_area());
            }
        }
        // In game mode animations get about 20 pictures a second, so that games get the rest.
        if self.in_game_mode() && now < self.now + GAME_FRAME_MS {
            return;
        }
        if self.menu == Menu::Notices && self.now / 60_000 != now / 60_000 {
            // How old they are.
            self.screen.change_top(self.menu_area(Menu::Notices));
        }
        self.now = now;
        self.animate_guard(now);
        for window in self.windows.iter_mut().flatten() {
            if let Some(motion) = window.motion {
                self.screen.change(window.motion_area());
                if motion.ended(now) || !self.effects {
                    window.motion = None;
                }
            }
        }
        for index in (0..MAX_WINDOWS).rev() {
            let over = |w: &Window| w.gone && w.motion.is_none();
            if self.windows[index].as_ref().is_some_and(over) {
                self.remove_window(index);
            }
        }
        if self.running
            && !self.greeted
            && !self.setup
            && !self.login
            && service_lookup(SVC_SOUNDS).is_ok()
        {
            self.greeted = true;
            sound::play(Sound::Startup);
        }
        // In case the icons do not start.
        if self.running
            && self
                .boot
                .is_some_and(|(_, start)| now > start + BOOT_MAX_MS)
        {
            self.boot = None;
            self.screen.change(self.screen.area);
        }
        if let Some(start) = self.menu_start {
            self.screen.change_top(self.menu_cover(self.menu));
            if now >= start + MOTION_MS || !self.effects {
                self.menu_start = None;
            }
        }
    }

    /// Says once that little memory is left, with the swap file: below 5% or 32 MiB, whichever is
    /// more. It can say it again after more than twice that came back.
    fn warn_of_memory(&mut self) {
        const MIB: u64 = 1024 * 1024;
        let Ok(caps) = libdelta::sys_caps() else {
            return;
        };
        let low = (caps.ram_total_bytes / 20).max(32 * MIB);
        let [_, swap_free, ..] = libdelta::swap_info();
        let free = caps.ram_free_bytes + u64::from(swap_free) * 4096;
        if free > 2 * low {
            self.memory_warned = false;
        } else if free < low && self.running && !self.memory_warned {
            let mut text = Text::<160>::default();
            let free = free / MIB;
            let _ = write!(
                text,
                "{} ({free} MiB). {}",
                tr("Memory is almost full", "Mało pamięci"),
                tr(
                    "Close programs you do not need.",
                    "Zamknij niepotrzebne programy."
                ),
            );
            println!("[screen] Low memory: {free} MiB free");
            self.memory_warned = self.message(LAUNCH_WARNING, &text).is_ok();
        }
    }

    /// Forgets programs that ended without closing their window.
    fn cleanup(&mut self) {
        let ended = |pid| !matches!(try_wait_pid(pid), Err(errno::EAGAIN | errno::EPERM));
        for i in 0..MAX_CHILDREN {
            let Some(child) = self.children[i] else {
                continue;
            };
            if self.moves(child.pid as u64) {
                continue;
            }
            let code = try_wait_pid(child.pid);
            if matches!(code, Err(errno::EAGAIN | errno::EPERM)) {
                continue;
            }
            self.children[i] = None;
            self.remove(child.pid as u64);
            // Stopped by the kernel. The message itself or the icons could otherwise fail forever.
            const FAULT: usize = 128;
            if let Some(app) = child
                .app
                .filter(|_| code.is_ok_and(|code| code >= FAULT && code != KILLED_EXIT_CODE))
                && child.kind == 0
                && child.user == self.user()
                && &*child.argument != HOME
            {
                let mut text = Text::<64>::default();
                let end = tr(
                    "stopped because of an error.",
                    "zatrzymał się z powodu błędu.",
                );
                text.push_str(APPS[app].label());
                text.push_str(" ");
                text.push_str(end);
                let _ = self.message(LAUNCH_ERROR, &text);
            }
        }
        for i in (0..MAX_WINDOWS).rev() {
            if let Some(pid) = self.windows[i].as_ref().map(|w| w.pid)
                && self.child(pid).is_none()
                && ended(pid as usize)
            {
                self.remove(pid);
            }
        }
        let guard = self.guard.as_ref().map(|guard| guard.window.pid);
        if let Some(pid) = guard.filter(|pid| ended(*pid as usize)) {
            self.remove(pid);
        }
        let (tray_pids, tray_count) = self.tray.pids();
        for &pid in &tray_pids[..tray_count] {
            if self.child(pid).is_none() && ended(pid as usize) {
                self.remove(pid);
            }
        }
        if self.running {
            self.start_home();
        }
    }

    /// Window that gets the keys: the last one that was active and can be seen. `None` if the icons
    /// on the desktop are active.
    fn focus(&self) -> Option<usize> {
        if self.home_active {
            return None;
        }
        let used = |i: &usize| self.windows[*i].as_ref().map(|w| w.used);
        let usual = |w: &Window| w.visible() && w.parent.is_none();
        let visible = |i: &usize| self.windows[*i].as_ref().is_some_and(usual);
        (0..MAX_WINDOWS).filter(visible).max_by_key(used)
    }

    fn focused(&mut self) -> Option<&mut Window> {
        let index = self.focus()?;
        self.windows[index].as_mut()
    }

    /// Number of the window that is held with the pointer.
    fn grabbed(&self) -> Option<u32> {
        match self.grab {
            Grab::Move(number, ..) | Grab::Resize(number, ..) | Grab::Content(number) => {
                Some(number)
            }
            _ => None,
        }
    }

    /// Place of the window with this number, if it can be seen.
    fn numbered(&self, number: u32) -> Option<usize> {
        let same = |w: &Window| w.number == number && w.visible();
        let mut windows = self.windows.iter();
        windows.position(|w| w.as_ref().is_some_and(same))
    }

    /// Gets keys and clicks.
    fn active(&mut self) -> Option<&mut Window> {
        match self.focus() {
            Some(index) => self.windows[index].as_mut(),
            None => self.home.as_mut(),
        }
    }

    /// Makes window `index` the active one, above the others.
    fn raise(&mut self, index: usize) {
        self.close_popups();
        self.home_active = false;
        self.last_used += 1;
        let slot = self.slot_place(index);
        if let Some(window) = &mut self.windows[index] {
            window.used = self.last_used;
            if core::mem::take(&mut window.minimized) {
                window.motion = Some(window::Motion::new(uptime_ms(), false, Some(slot)));
            }
        }
        self.arrange(index);
    }

    /// Puts window `index` above all others of its kind. Those that stay on top come later, and
    /// menus last.
    fn arrange(&mut self, index: usize) {
        self.arrange_quietly(index);
        self.screen.change(self.screen.area);
    }

    fn arrange_quietly(&mut self, index: usize) {
        let count = self.windows.iter().flatten().count();
        self.windows[index..count].rotate_left(1);
        let level = |w: &Option<Window>| w.as_ref().map_or(0, Window::level);
        let own = level(&self.windows[count - 1]);
        let higher = |w: &Option<Window>| level(w) > own;
        if let Some(first) = self.windows[..count].iter().position(higher) {
            self.windows[first..count].rotate_right(1);
        }
    }

    /// Number of the window that a menu belongs to in the end, or of the window itself.
    fn root(&self, window: &Window) -> u32 {
        let mut number = window.number;
        let mut parent = window.parent;
        // Menus of menus are not deeper than there are windows.
        for _ in 0..MAX_WINDOWS {
            let Some(next) = parent else { break };
            number = next;
            let mut windows = self.windows.iter().flatten();
            parent = windows.find(|w| w.number == next).and_then(|w| w.parent);
        }
        number
    }

    /// Asks programs to close their menus.
    fn close_popups(&mut self) {
        for window in self.windows.iter_mut().flatten() {
            if window.parent.is_some() && window.visible() {
                window.send(Event::key(KeyCode::CloseWindow, 0));
            }
        }
    }

    /// Dock slot of the program that has opened this window, if it has one.
    fn app_slot(&self, window: &Window) -> Option<usize> {
        let app = self.child(window.pid)?.app?;
        let pin = self.pins.list().iter().position(|pin| *pin == app);
        pin.map(|pin| pin + 1)
    }

    /// Dock slots after the programs: how many there are, and the window behind one of them.
    fn other(&self, position: usize) -> (usize, Option<usize>) {
        let mut numbers = [u32::MAX; MAX_WINDOWS];
        let mut count = 0;
        for window in self.windows.iter().flatten() {
            if window.open() && window.parent.is_none() && self.app_slot(window).is_none() {
                numbers[count] = window.number;
                count += 1;
            }
        }
        numbers.sort_unstable();
        let number = numbers.get(position).copied().unwrap_or(u32::MAX);
        let find = |w: &Option<Window>| w.as_ref().is_some_and(|w| w.number == number);
        (count, self.windows.iter().position(find))
    }

    /// Whether window `index` belongs to a dock slot.
    fn in_slot(&self, index: usize, slot: usize) -> bool {
        let pinned = self.pins.list().len();
        if slot > pinned {
            return self.other(slot - pinned - 1).1 == Some(index);
        }
        let window = self.windows[index].as_ref();
        window.is_some_and(|w| w.open() && w.parent.is_none() && self.app_slot(w) == Some(slot))
    }

    /// Program of a slot, as a place in [`APPS`]. Others only have their window.
    fn slot_app(&self, slot: usize) -> Option<usize> {
        match self.pins.list().get(slot.checked_sub(1)?) {
            Some(app) => Some(*app),
            None => self.child(self.slot_window(slot)?.pid)?.app,
        }
    }

    /// Window of a slot after the programs that stay in the dock.
    fn slot_window(&self, slot: usize) -> Option<&Window> {
        let position = slot.checked_sub(self.pins.list().len() + 1)?;
        self.windows[self.other(position).1?].as_ref()
    }

    fn slot_owner(&self, slot: usize) -> Owner {
        if slot == 0 {
            return Owner::Start;
        }
        match self.pins.list().get(slot - 1) {
            Some(app) => Owner::App(*app),
            None => Owner::Window(self.slot_window(slot).map_or(0, |window| window.number)),
        }
    }

    /// Takes the dock one step further.
    fn move_dock(&mut self) {
        let slowly = self.effects && !self.in_game_mode();
        let launching = self.launching.filter(|new| slowly && !new.linux);
        let place = |new: Launching| APPS.iter().position(|app| *app.name == *new.name);
        let starting = launching.and_then(place);
        let starting = starting.filter(|app| self.pins.list().contains(app));
        let starting = starting.map(Owner::App);
        if !self.moving.waits(starting) && !self.screen.changed() {
            return;
        }
        let mut items = [Item::START; dock::SLOTS];
        let count = (self.dock.count + 1).min(items.len());
        for (slot, item) in items[..count].iter_mut().enumerate().skip(1) {
            let window = slot.checked_sub(self.pins.list().len() + 1);
            let window = window.and_then(|position| self.other(position).1);
            *item = Item {
                owner: self.slot_owner(slot),
                look: match (window, self.slot_app(slot)) {
                    (Some(index), _) => self.look(index),
                    (_, Some(app)) => Look::Drawn(APPS[app].icon),
                    _ => Look::default(),
                },
                linux: self
                    .slot_window(slot)
                    .is_some_and(|w| w.flags & DESKTOP_LINUX != 0),
                open: (0..MAX_WINDOWS).any(|index| self.in_slot(index, slot)),
            };
        }
        let changed = self
            .moving
            .follow(self.dock, &items[..count], starting, self.now, slowly);
        self.screen.change_top(changed);
    }

    /// Icon of window `index`.
    fn look(&mut self, index: usize) -> Look {
        let Some(window) = &self.windows[index] else {
            return Look::default();
        };
        if let Some(look) = window.look {
            return look;
        }
        let look = self.find_look(window);
        if let Some(window) = &mut self.windows[index] {
            window.look = Some(look);
        }
        look
    }

    /// Its own icon, the one of its program, or a letter.
    fn find_look(&self, window: &Window) -> Look {
        if let Some(own) = self.pictures.window(window.number) {
            return own;
        }
        if let Some(app) = self.child(window.pid).and_then(|child| child.app) {
            return Look::Drawn(APPS[app].icon);
        }
        let drawn = |name: &str| icons::program(name).map(Look::Drawn);
        if !window.program.is_empty() {
            let mut names = window.program.lines();
            let known = |name| {
                self.pictures
                    .program("linux:", name)
                    .or_else(|| drawn(name))
            };
            let first = names.clone().next().unwrap_or("");
            return names.find_map(known).unwrap_or_else(|| Look::letter(first));
        }
        let mut list = [ProcessInfo::default(); 64];
        let count = libdelta::processes(&mut list).unwrap_or(0);
        let mut list = list[..count.min(64)].iter();
        let process = list.find(|process| u64::from(process.pid) == window.pid);
        let name = process.map(|p| &p.name[..usize::from(p.name_len).min(p.name.len())]);
        let name = name.and_then(|name| core::str::from_utf8(name).ok());
        let name = name.unwrap_or("");
        let name = name.split_once(".hsapp").map_or(name, |(name, _)| name);
        let program = self.pictures.program("app:", name).or_else(|| drawn(name));
        program.unwrap_or_else(|| {
            Look::letter(if name.is_empty() {
                window.title()
            } else {
                name
            })
        })
    }

    /// An icon has come, or a window says which program it belongs to.
    fn set_icon(&mut self, owner: (u64, u8), packet: &DesktopPacket) -> Result<DesktopPacket> {
        match packet.arg {
            ICON_OF_PROGRAM => {
                let child = self.child(owner.0);
                if !child.is_some_and(|c| &*c.argument == ICONS && c.user == self.user()) {
                    return Err(errno::EPERM);
                }
                self.pictures.take_program(packet)?;
                self.windows
                    .iter_mut()
                    .flatten()
                    .for_each(|window| window.look = None);
                for app in &mut self.user_apps[..self.user_app_count] {
                    app.find_look(&self.pictures);
                }
                if matches!(self.menu, Menu::Start(_)) {
                    let area = shell::start_area(self.screen.area, self.start_count());
                    self.screen.change_top(area);
                }
            }
            ICON_OF_WINDOW => {
                let mut windows = self.windows.iter_mut().flatten();
                let window = windows.find(|w| w.is(owner)).ok_or(errno::ENOENT)?;
                if packet.shm_id != 0 {
                    self.pictures.take_window(window.number, packet)?;
                }
                window.set_program(packet.text_str());
                window.look = None;
                self.screen.change(shell::topbar_area(self.screen.area));
            }
            _ => return Err(errno::EINVAL),
        }
        self.screen.change_top(self.moving.rest());
        Ok(DesktopPacket::empty())
    }

    /// Lets the program for that read the icons of the installed programs, if there are others than
    /// the last time. `sum` stands for what `folder` has.
    fn ask_icons(&mut self, folder: shell::Folder, sum: u32) {
        let last = &mut self.icons_known[usize::from(folder == shell::Folder::Linux)];
        if last.replace(sum) == Some(sum) {
            return;
        }
        let user = self.user();
        let start = || -> Result<usize> {
            let elf = fs::read("/system/bin/app-icons")?;
            spawn("app-icons", "app-icons", &elf, &[])
        };
        let free = self.children.iter_mut().find(|c| c.is_none());
        let Some(free) = free else {
            return;
        };
        match start() {
            Ok(pid) => {
                *free = Some(Child {
                    pid,
                    app: None,
                    argument: Text::from(ICONS),
                    kind: 0,
                    user,
                });
            }
            Err(code) => println!("[screen] The icons were not read: error {code}"),
        }
    }

    /// The programs in the open folder of Start have changed: finds their icons.
    fn look_at_apps(&mut self, folder: shell::Folder) {
        let mix = |sum: u32, byte: u8| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let mut sum = self.user();
        for app in &mut self.user_apps[..self.user_app_count] {
            app.find_look(&self.pictures);
            if matches!(app.kind, shell::Kind::Program | shell::Kind::Linux { .. }) {
                sum = app.path.bytes().chain(app.file.bytes()).fold(sum, mix);
            }
        }
        if sum != self.user() {
            self.ask_icons(folder, sum);
        }
    }

    fn slot_name(&self, slot: usize) -> Text<64> {
        Text::from(match (self.slot_window(slot), self.slot_app(slot)) {
            _ if slot == 0 => "Start",
            (Some(window), _) => window.program_name(),
            (_, app) => app.map_or("", |app| APPS[app].label()),
        })
    }

    /// Name of the program whose window is active, for the menu under it.
    fn app_title(&self) -> Text<64> {
        let window = self.focus().and_then(|i| self.windows[i].as_ref());
        Text::from(window.map_or("", Window::program_name))
    }

    /// Does what an entry of the menu under the name of the program says.
    fn choose_app(&mut self, item: usize) {
        let Some(index) = self.focus() else { return };
        let name = |window: &Window| {
            Text::<64>::from(match window.program.is_empty() {
                true => window.name(),
                false => window.program_name(),
            })
        };
        let name = self.windows[index].as_ref().map_or(Text::default(), name);
        let mut with = |program: &str| {
            if let Err(code) = self.launch(program, &name) {
                println!("[screen] {program} did not start: error {code}");
            }
        };
        match item {
            0 => with("Help"),
            1 => with("Settings"),
            2 => self.minimize(index),
            3 => {
                for other in (0..MAX_WINDOWS).filter(|i| *i != index) {
                    let open = self.windows[other].as_ref().is_some_and(|w| w.open());
                    let shown = self.windows[other].as_ref().is_some_and(|w| !w.minimized);
                    if open && shown {
                        self.minimize(other);
                    }
                }
            }
            4 => {
                for other in 0..MAX_WINDOWS {
                    let hidden = self.windows[other].as_ref().is_some_and(|w| w.minimized);
                    if hidden {
                        self.raise(other);
                    }
                }
                // The active window stays in front.
                self.raise(index);
            }
            _ => self.close_focused(),
        }
    }

    /// Keeps a program in the dock, or not any more.
    fn pin(&mut self, app: usize) {
        self.pins.toggle(app);
        let settings = settings::set(&settings::load(), "dock", &self.pins.names());
        if let Err(code) = settings::save(&settings) {
            println!("[screen] The dock was not saved: error {code}");
        }
        for window in self.windows.iter_mut().flatten() {
            window.send(Event::key(KeyCode::Settings, 0));
        }
        self.change_dock();
    }

    /// Opens a program or shows its windows. Another click shows the next one, or hides the only
    /// one.
    fn press_slot(&mut self, slot: usize) {
        if slot == 0 {
            return self.set_menu(Menu::Start(0));
        }
        let mut windows = (0..MAX_WINDOWS).filter(|i| self.in_slot(*i, slot));
        let (first, last) = (windows.next(), windows.next_back());
        match (first, last.or(first)) {
            (Some(first), Some(last)) if self.focus() == Some(last) => {
                if first == last {
                    self.minimize(last);
                } else {
                    self.raise(first);
                }
            }
            (_, Some(last)) => self.raise(last),
            _ => {
                if let Some(app) = self.slot_app(slot) {
                    self.open(APPS[app].name);
                }
            }
        }
    }

    /// Window whose menus are in the top bar.
    fn menu_window(&self) -> Option<&Window> {
        match self.focus() {
            Some(index) => self.windows[index].as_ref(),
            None => self.home.as_ref(),
        }
    }

    /// Titles of the menus: those of the program, then Window and Help.
    fn tabs(&self) -> Tabs {
        let mut tabs = Tabs::default();
        let window = self.menu_window();
        let menus = window.iter().flat_map(|w| w.menus.iter());
        let own = menus.filter(|m| !m.title.is_empty()).map(|m| m.title);
        let others = [
            self.focus().map(|_| tr("Window", "Okno")),
            Some(tr("Help", "Pomoc")),
        ];
        let others = others.into_iter().flatten().map(Text::from);
        for (place, title) in tabs.iter_mut().zip(own.chain(others)) {
            *place = title;
        }
        tabs
    }

    fn tab(&self, index: usize) -> Rect {
        let title = self.focus().and_then(|i| self.windows[i].as_ref());
        shell::tab_area(title.map_or("", Window::program_name), &self.tabs(), index)
    }

    /// What a menu in the top bar belongs to: a menu of the program, or 0 for Window and 1 for Help.
    fn bar_menu(&self, bar: usize) -> core::result::Result<&ProgramMenu, usize> {
        let window = self.menu_window();
        let menus = window.iter().flat_map(|w| w.menus.iter());
        let mut own = menus.filter(|m| !m.title.is_empty());
        let count = own.clone().count();
        let others = if self.focus().is_some() { 0 } else { 1 };
        own.nth(bar).ok_or(bar.saturating_sub(count) + others)
    }

    /// Entries of the ★ menu. Without an account there is nothing to leave.
    fn commands(&self, menu: Menu) -> impl Iterator<Item = Command> + use<> {
        use Command::*;
        let (session, others) = (self.session.is_some(), self.others);
        let all: &[Command] = match menu {
            Menu::Security(_) => &[Lock, Switch, LogOut, Tasks, Restart, Off, Cancel],
            _ => &[About, Settings, Help, Lock, Switch, LogOut, Restart, Off],
        };
        all.iter().copied().filter(move |command| match command {
            Lock | LogOut => session,
            Switch => session && others,
            _ => true,
        })
    }

    fn labels(&self, menu: Menu) -> Labels {
        let mut labels = Labels::default();
        match menu {
            Menu::System(_) | Menu::Security(_) => {
                for command in self.commands(menu) {
                    match command {
                        Command::About => labels.add(tr("About this computer", "O tym komputerze")),
                        Command::Settings => labels.add(tr("Settings", "Ustawienia")),
                        Command::Help => labels.add(tr("Help", "Pomoc")),
                        Command::Lock => labels.add(tr("Lock", "Zablokuj")),
                        Command::Switch => labels.add(tr("Switch user", "Przełącz użytkownika")),
                        Command::LogOut => {
                            let mut text = Text::<40>::from(tr("Log out ", "Wyloguj "));
                            text.push_str(self.session.as_ref().map_or("", |s| s.name()));
                            labels.add(&text);
                        }
                        Command::Tasks => labels.add(tr("Task Manager", "Menedżer zadań")),
                        Command::Cancel => labels.add(tr("Cancel", "Anuluj")),
                        Command::Restart => labels.add(tr("Restart", "Uruchom ponownie")),
                        Command::Off => labels.add(tr("Switch off", "Wyłącz komputer")),
                    }
                }
            }
            Menu::Bar(bar, _) => match self.bar_menu(bar) {
                Ok(own) => own.items[..own.count].iter().for_each(|i| labels.add(&i.1)),
                Err(0) => {
                    labels.add(tr("Close\tAlt+F4", "Zamknij\tAlt+F4"));
                    labels.add(tr("Minimize", "Minimalizuj"));
                    labels.add(tr("Next window\tAlt+Tab", "Następne okno\tAlt+Tab"));
                    let window = self.menu_window();
                    let mut option = |name, on: fn(&Window) -> bool| {
                        let mut text = Text::<40>::from(name);
                        if window.is_some_and(on) {
                            text.push_str("\t✓");
                        }
                        labels.add(&text);
                    };
                    option(tr("Always on top", "Zawsze na wierzchu"), |w| w.on_top);
                    option(tr("Without a border", "Bez ramki"), |w| w.borderless);
                    if window.is_some_and(|w| w.resizable) {
                        labels.add(tr("Fill the screen", "Cały ekran"));
                    }
                }
                Err(_) => labels.add(tr("Keys and mouse", "Klawisze i mysz")),
            },
            Menu::Tray(pid, _) => self.tray.menu_items(pid, |s| labels.add(s)),
            Menu::App(_) => {
                let name = self.app_title();
                let mut about = Text::<40>::from(tr("About ", "O programie "));
                about.push_str(&name);
                labels.add(&about);
                labels.add(tr("Settings", "Ustawienia"));
                labels.add(tr("Hide", "Ukryj"));
                labels.add(tr("Hide others", "Ukryj pozostałe"));
                labels.add(tr("Show all", "Pokaż wszystkie"));
                let mut quit = Text::<40>::from(tr("Quit ", "Zakończ "));
                quit.push_str(&name);
                quit.push_str("\tAlt+F4");
                labels.add(&quit);
            }
            Menu::Dock(slot, _) => {
                if slot == 0 || slot > self.dock.count {
                    return labels;
                }
                let windows = (0..MAX_WINDOWS).any(|i| self.in_slot(i, slot));
                labels.add(match windows {
                    false => tr("Open", "Otwórz"),
                    true => tr("Close", "Zamknij"),
                });
                if self.slot_app(slot).is_some() {
                    labels.add(match slot <= self.pins.list().len() {
                        true => tr("Unpin from the dock", "Odepnij od docka"),
                        false => tr("Pin to the dock", "Przypnij do docka"),
                    });
                }
            }
            _ => {}
        }
        labels
    }

    /// Does what an item of a menu in the top bar says.
    fn choose_bar(&mut self, bar: usize, item: usize) {
        match self.bar_menu(bar) {
            Ok(own) => {
                let number = own.items[item].0;
                if let Some(window) = self.active() {
                    window.send(Event::key(KeyCode::MenuAction, number));
                }
            }
            Err(0) => match (item, self.focus()) {
                (0, _) => self.close_focused(),
                (1, Some(index)) => self.minimize(index),
                (2, _) => self.next_window(),
                (3, Some(index)) => {
                    if let Some(window) = &mut self.windows[index] {
                        window.on_top = !window.on_top;
                    }
                    self.arrange(index);
                }
                (4, Some(index)) => self.toggle_border(index),
                (_, Some(index)) => self.fill(index),
                _ => {}
            },
            Err(_) => {
                let name = self.menu_window().map_or("", Window::name);
                let name = Text::<64>::from(if self.focus().is_some() { name } else { "" });
                if let Err(code) = self.launch("Help", &name) {
                    println!("[screen] Help did not start: error {code}");
                }
            }
        }
    }

    /// Lets a window fill the screen, or gives it its old size.
    fn fill(&mut self, index: usize) {
        let borderless = |w: &Window| w.borderless;
        let room = self.full_room(self.windows[index].as_ref().is_some_and(borderless));
        if let Some(window) = &mut self.windows[index] {
            let full = window.toggle_full(room);
            sound::play(if full {
                Sound::Maximize
            } else {
                Sound::Restore
            });
        }
    }

    fn toggle_border(&mut self, index: usize) {
        let rooms = [false, true].map(|b| self.full_room(b));
        if let Some(window) = &mut self.windows[index] {
            let old = usize::from(window.borderless);
            window.toggle_border([rooms[old], rooms[1 - old]]);
            self.screen.change(self.screen.area);
        }
    }

    /// The window that was not active for the longest time comes up, so repeating it shows all of
    /// them.
    fn next_window(&mut self) {
        let windows = self.windows.iter().enumerate();
        let open = windows
            .filter_map(|(i, w)| Some((i, w.as_ref().filter(|w| w.open() && w.parent.is_none())?)));
        if let Some((oldest, _)) = open.min_by_key(|(_, w)| w.used) {
            self.raise(oldest);
        }
    }

    /// Number of tiles currently shown in Start.
    fn start_count(&self) -> usize {
        shell::start_apps().len()
            + match shell::folder() {
                shell::Folder::Utilities => 0,
                _ => self.user_app_count,
            }
    }

    /// The programs of the Linux system, from its `.desktop` files.
    fn find_linux_apps(&mut self) {
        let cap = shell::start_capacity(self.screen.area);
        let mut list = [shell::UserApp::default(); shell::MAX_USER_APPS];
        list[0] = shell::UserApp {
            name: Text::from("Terminal"),
            path: Text::default(),
            kind: shell::Kind::LinuxTerminal,
            ..Default::default()
        };
        list[1] = shell::UserApp {
            name: Text::from("Linux"),
            path: Text::default(),
            kind: shell::Kind::LinuxTool,
            ..Default::default()
        };
        let mut count = 2;
        let mut folder = Text::<140>::from(&*linux::root());
        folder.push_str("/usr/share/applications");
        let names = fs::list(&folder).ok();
        let names = names.as_deref().and_then(|n| core::str::from_utf8(n).ok());
        for line in names.unwrap_or("").lines() {
            let Some(name) = line.strip_prefix("[FILE] ") else {
                continue;
            };
            let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
            if count >= cap || !name.ends_with(".desktop") {
                continue;
            }
            let mut path = Text::<240>::from(&*folder);
            let _ = write!(path, "/{name}");
            let Ok(file) = fs::read(&path) else {
                continue;
            };
            let text = core::str::from_utf8(&file).unwrap_or("");
            if let Some(entry) = linux::entry(text, libdelta_ui::i18n::polish()) {
                list[count] = shell::UserApp {
                    name: Text::from(entry.name),
                    path: entry.command,
                    kind: shell::Kind::Linux {
                        terminal: entry.terminal,
                    },
                    file: Text::from(name.trim_end_matches(".desktop")),
                    look: Look::default(),
                };
                count += 1;
            }
        }
        list[2..count].sort_unstable_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        self.user_apps = list;
        self.user_app_count = count;
        self.look_at_apps(shell::Folder::Linux);
    }

    /// Scans `/user/apps` (and `/user/<account>/apps`) for user-installed `.hsapp` bundles or ELFs.
    fn refresh_user_apps(&mut self) {
        match shell::folder() {
            shell::Folder::Main => {}
            shell::Folder::Utilities => return,
            shell::Folder::Linux => return self.find_linux_apps(),
        }
        let cap = shell::start_capacity(self.screen.area);
        let mut list = [shell::UserApp::default(); shell::MAX_USER_APPS];
        let mut count = 0usize;
        // First, so that it is always at the same place.
        let first = usize::from(cap > 0 && linux::is_ready());
        if first > 0 {
            list[0] = shell::UserApp {
                name: Text::from("Linux"),
                path: Text::default(),
                kind: shell::Kind::LinuxFolder,
                ..Default::default()
            };
            count = 1;
        }
        let mut account_dir = Text::<64>::default();
        if let Some(session) = &self.session {
            account_dir.push_str("/user/");
            account_dir.push_str(session.name());
            account_dir.push_str("/apps");
        }
        let dirs = ["/user/apps", &*account_dir];
        for dir in dirs {
            if dir.is_empty() {
                continue;
            }
            let Ok(entries) = fs::list(dir) else {
                continue;
            };
            let text = core::str::from_utf8(&entries).unwrap_or("");
            for line in text.lines() {
                if count >= cap {
                    break;
                }
                let (name, path) = if let Some(raw) = line.strip_prefix("[DIR]  ") {
                    let raw = raw.trim_end_matches('/');
                    let Some(stem) = raw.strip_suffix(".hsapp") else {
                        continue;
                    };
                    if stem.is_empty() || stem.starts_with('.') {
                        continue;
                    }
                    let mut p = Text::<160>::from(dir);
                    p.push_str("/");
                    p.push_str(raw);
                    p.push_str("/exec");
                    if fs::stat(&p).is_err() {
                        continue;
                    }
                    (Text::<32>::from(stem), p)
                } else if let Some(rest) = line.strip_prefix("[FILE] ") {
                    let raw = rest.rsplit_once(" (").map_or(rest, |(n, _)| n);
                    if raw.is_empty() || raw.starts_with('.') {
                        continue;
                    }
                    let skip = [
                        ".txt", ".md", ".png", ".jpg", ".jpeg", ".cfg", ".json", ".hspkg", ".log",
                        ".stheme", ".ttf", ".otf",
                    ];
                    if skip.iter().any(|ext| raw.ends_with(ext)) {
                        continue;
                    }
                    let stem = raw
                        .strip_suffix(".hsapp")
                        .or_else(|| raw.strip_suffix(".elf"))
                        .unwrap_or(raw);
                    let mut p = Text::<160>::from(dir);
                    p.push_str("/");
                    p.push_str(raw);
                    (Text::<32>::from(stem), p)
                } else {
                    continue;
                };
                if list[..count].iter().any(|a| *a.name == *name) {
                    continue;
                }
                let kind = shell::Kind::Program;
                list[count] = shell::UserApp {
                    name,
                    path,
                    kind,
                    ..Default::default()
                };
                count += 1;
            }
        }
        list[first..count].sort_unstable_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        self.user_apps = list;
        self.user_app_count = count;
        self.look_at_apps(shell::Folder::Main);
    }

    fn launch_user_app(&mut self, app: shell::UserApp) {
        let started = match app.kind {
            shell::Kind::Program => self.launch_program(&app),
            shell::Kind::LinuxTool => self.launch("Linux", ""),
            shell::Kind::LinuxTerminal => self.launch("Terminal", linux::TERMINAL),
            shell::Kind::Linux { terminal: true } => {
                let mut argument = Text::<64>::from(linux::TERMINAL);
                argument.push_str(&app.path);
                match argument.len() == linux::TERMINAL.len() + app.path.len() {
                    true => self.launch("Terminal", &argument),
                    false => Err(errno::EINVAL),
                }
            }
            shell::Kind::Linux { terminal: false } => self.launch_linux(&app),
            // It opens in Start.
            shell::Kind::LinuxFolder => Ok(()),
        };
        if let Err(code) = started {
            println!("[screen] {} did not start: error {code}", &*app.name);
            let mut msg = Text::<96>::default();
            let _ = write!(
                msg,
                "{} {}",
                &*app.name,
                tr("could not start.", "nie uruchomił się.")
            );
            let _ = self.message(LAUNCH_ERROR, &msg);
        }
    }

    /// A program of the Linux system that opens windows.
    fn launch_linux(&mut self, app: &shell::UserApp) -> Result<()> {
        // The system starts it with the rights and the folder of the account.
        let elf = fs::read(linux::PROGRAM)?;
        let user = self.user();
        let home = fs::home();
        let free = self.children.iter_mut().find(|c| c.is_none());
        let slot = free.ok_or(errno::ENOMEM)?;
        // Arguments, an empty one, variables, an empty one.
        let mut info = Text::<400>::default();
        let _ = write!(
            info,
            "{}\0/bin/sh\0-c\0exec {}\0\0HOME={}\0PWD={}\0\0",
            linux::PROGRAM,
            &*app.path,
            &*home,
            &*home
        );
        let mut name = Text::<APP_NAME>::from("linux:");
        name.push_str(&app.name);
        let pid = spawn(&name, "linux", &elf, info.as_bytes())?;
        *slot = Some(Child {
            pid,
            app: None,
            argument: Text::default(),
            kind: 0,
            user,
        });
        self.launching = Some(Launching::new(pid, &app.name, true));
        Ok(())
    }

    /// What the firewall calls the program at `path`. Paths such as `/user/desktop/...` are different
    /// files for each account.
    fn app_name(&self, path: &str) -> Text<APP_NAME> {
        let mut name = Text::default();
        let session = self.session.as_ref().map_or("", |session| session.name());
        let own = path.strip_prefix("/user/").filter(|rest| {
            let first = rest.split('/').next().unwrap_or("");
            first != session && !vfs_core::accounts::SHARED.contains(&first)
        });
        let _ = match own {
            Some(rest) => write!(name, "/user/{session}/{rest}"),
            None => write!(name, "{path}"),
        };
        name
    }

    fn launch_program(&mut self, app: &shell::UserApp) -> Result<()> {
        fs::read(&app.path).and_then(|elf| {
            if !elf.starts_with(b"\x7fELF") {
                return Err(errno::EINVAL);
            }
            let user = self.user();
            let name = self.app_name(&app.path);
            let free = self.children.iter_mut().find(|c| c.is_none());
            let slot = free.ok_or(errno::ENOMEM)?;
            // Its path as the first argument, so that a C program knows where its files are
            // (`argv[0]`, `readlink("/proc/self/exe")`, `SDL_GetBasePath`).
            let mut info = [0u8; 164];
            let path = (*app.path).as_bytes();
            let len = path.len().min(info.len() - 3);
            info[..len].copy_from_slice(&path[..len]);
            let pid = spawn(&name, &app.name, &elf, &info[..len + 3])?;
            *slot = Some(Child {
                pid,
                app: None,
                argument: Text::default(),
                kind: 0,
                user,
            });
            self.launching = Some(Launching::new(pid, &app.name, false));
            Ok(())
        })
    }

    fn menu_area(&self, menu: Menu) -> Rect {
        let screen = self.screen.area;
        match menu {
            Menu::None => Rect::new(0, 0, 0, 0),
            Menu::Notices => self.notifs.panel(screen, self.user()),
            Menu::Start(_) => shell::start_area(screen, self.start_count()),
            Menu::Tray(pid, _) => {
                let labels = self.labels(menu);
                let labels = &labels.all()[..labels.1];
                let (items, _) = self.tray.items(screen, self.user());
                let item = items.into_iter().flatten().find(|(p, _)| *p == pid);
                let right = item.map_or(screen.w - 6, |(_, area)| area.x + area.w);
                // As wide as the menu would be at the left edge, ending under its thing.
                let wide = menu::area(0, 0, labels, screen).w;
                let x = (right - wide).max(6);
                menu::area(x, TOPBAR_HEIGHT + 4, labels, screen)
            }
            Menu::Security(_) => {
                let labels = self.labels(menu);
                let labels = &labels.all()[..labels.1];
                let Rect { w, h, .. } = menu::area(0, 0, labels, screen);
                Rect::new((screen.w - w) / 2, (screen.h - h) / 2, w, h)
            }
            Menu::System(_) | Menu::Bar(..) | Menu::Dock(..) | Menu::App(_) => {
                let (x, y) = match menu {
                    Menu::Bar(bar, _) => (self.tab(bar).x, TOPBAR_HEIGHT + 4),
                    Menu::App(_) => (shell::title_area("").x, TOPBAR_HEIGHT + 4),
                    // Above the dock.
                    Menu::Dock(slot, _) => (self.dock.slot(slot).x, screen.h),
                    _ => (6, TOPBAR_HEIGHT + 4),
                };
                let bottom = match menu {
                    Menu::Dock(..) => self.dock.space() + 8,
                    _ => 0,
                };
                let room = Rect::new(0, 0, screen.w, screen.h - bottom);
                let labels = self.labels(menu);
                menu::area(x, y, &labels.all()[..labels.1], room)
            }
        }
    }

    /// The menu with its shadow.
    fn menu_cover(&self, menu: Menu) -> Rect {
        if matches!(menu, Menu::Security(_)) {
            // The rest of the screen is dark.
            return self.screen.area;
        }
        shadow::MENU.area(self.menu_area(menu))
    }

    fn set_menu(&mut self, menu: Menu) {
        if let (Menu::Start(old), Menu::Start(new)) = (self.menu, menu) {
            let count = self.start_count();
            for tile in [old, new] {
                let tile = shell::start_tile(self.screen.area, count, tile);
                self.screen.change_top(tile);
            }
            self.menu = menu;
            return;
        }
        if let (Menu::Security(_), Menu::Security(_)) = (self.menu, menu) {
            // The dark screen around it stays.
            self.menu = menu;
            return self.screen.change_top(self.menu_area(menu));
        }
        if matches!(menu, Menu::Start(_)) && !matches!(self.menu, Menu::Start(_)) {
            self.refresh_user_apps();
        }
        if menu == Menu::None {
            shell::open_folder(shell::Folder::Main);
        }
        let counts = |menu| matches!(menu, Menu::System(_) | Menu::Security(_));
        if counts(menu) && !counts(self.menu) {
            self.others = count_accounts() > 1;
        }
        self.start_glass.forget();
        self.screen.change_top(self.menu_cover(self.menu));
        self.screen.change_top(self.menu_cover(menu));
        if self.menu == Menu::None && menu != Menu::None {
            sound::play(Sound::Menu);
            self.menu_start = Some(uptime_ms());
        }
        // The title of an open menu is highlighted.
        let bar = shell::topbar_area(self.screen.area);
        self.screen.change_top(bar);
        self.change_dock();
        self.menu = menu;
    }

    fn change_dock(&mut self) {
        self.screen.change_top(self.dock.area());
    }

    /// Menu entry at a point.
    fn menu_entry(&self, x: i32, y: i32) -> Option<Menu> {
        let screen = self.screen.area;
        match self.menu {
            Menu::None | Menu::Notices => None,
            Menu::Start(_) => {
                let count = self.start_count();
                (0..count)
                    .find(|i| shell::start_tile(screen, count, *i).contains(x, y))
                    .map(Menu::Start)
            }
            Menu::System(_)
            | Menu::Bar(..)
            | Menu::Dock(..)
            | Menu::Tray(..)
            | Menu::App(_)
            | Menu::Security(_) => {
                let count = self.labels(self.menu).1;
                let item = menu::hit(self.menu_area(self.menu), count, x, y)?;
                Some(match self.menu {
                    Menu::Bar(bar, _) => Menu::Bar(bar, item),
                    Menu::Dock(slot, _) => Menu::Dock(slot, item),
                    Menu::Tray(tray, _) => Menu::Tray(tray, item),
                    Menu::App(_) => Menu::App(item),
                    Menu::Security(_) => Menu::Security(item),
                    _ => Menu::System(item),
                })
            }
        }
    }

    /// Shows a folder in Start, which was at `old_cover`.
    fn enter_folder(&mut self, folder: shell::Folder, old_cover: Rect) {
        shell::open_folder(folder);
        self.start_glass.forget();
        self.screen.change_top(old_cover);
        self.set_menu(Menu::Start(0));
    }

    fn choose(&mut self, menu: Menu) {
        // Closing the menu leaves the folder, so find the program first.
        let in_folder = shell::in_folder();
        let in_utilities = shell::folder() == shell::Folder::Utilities;
        let built_in = shell::start_apps();
        let old_cover = self.menu_cover(self.menu);
        self.set_menu(Menu::None);
        sound::play(Sound::Command);
        match menu {
            Menu::Start(index) => {
                if !in_utilities && index >= built_in.len() {
                    let user_idx = index - built_in.len();
                    if user_idx < self.user_app_count {
                        let app = self.user_apps[user_idx];
                        if app.kind == shell::Kind::LinuxFolder {
                            return self.enter_folder(shell::Folder::Linux, old_cover);
                        }
                        self.launch_user_app(app);
                    }
                    return;
                }
                let app = if in_folder {
                    built_in.start + index
                } else {
                    self.start_order.app_at(index)
                };
                if app == shell::FOLDER {
                    return self.enter_folder(shell::Folder::Utilities, old_cover);
                }
                self.open(APPS[app].name)
            }
            Menu::Bar(bar, item) => self.choose_bar(bar, item),
            Menu::Tray(pid, item) => self.tray.send(pid, KeyCode::MenuAction, 0, item as u64),
            Menu::App(item) => self.choose_app(item),
            Menu::Dock(slot, 0) => self.open_or_close(slot),
            Menu::Dock(slot, _) => {
                if let Some(app) = self.slot_app(slot) {
                    self.pin(app);
                }
            }
            Menu::System(item) | Menu::Security(item) => match self.commands(menu).nth(item) {
                Some(Command::About) => self.open("System"),
                Some(Command::Settings) => self.open("Settings"),
                Some(Command::Help) => self.open("Help"),
                Some(Command::Lock) => self.leave(Leaving::Lock),
                Some(Command::Switch) => self.leave(Leaving::Switch),
                Some(Command::LogOut) => self.leave(Leaving::LogOut),
                Some(Command::Tasks) => self.open("Tasks"),
                Some(Command::Restart) => self.end(End::Restart),
                Some(Command::Off) => self.end(End::Off),
                Some(Command::Cancel) | None => {}
            },
            Menu::None | Menu::Notices => {}
        }
    }

    /// Asks the programs of the account to end, or only the one with the icons if the others go
    /// on. Then the accounts are shown. Before the computer is switched off, all programs end.
    fn leave(&mut self, how: Leaving) {
        if self.leaving.is_some() {
            return;
        }
        self.close_guard();
        self.set_menu(Menu::None);
        self.grab = Grab::None;
        self.leaving = Some((how, uptime_ms()));
        self.waiting = match (how, &self.session) {
            (Leaving::Lock, Some(session)) => Text::from(session.name()),
            _ => Text::default(),
        };
        // Not while the computer is switched off, which has a sound of its own.
        if self.ends.is_none() && self.session.is_some() {
            sound::play(Sound::Logoff);
        }
        for window in self.windows.iter_mut().flatten() {
            if how != Leaving::LogOut {
                window.away = true;
            } else if !window.away || self.ends.is_some() {
                window.close();
            }
        }
        // The login screen stays, for the farewell.
        let stays = how == Leaving::LogOut && (self.home_is(LOGIN) || self.home_is(FAREWELL));
        if let Some(home) = self.home.as_mut().filter(|_| !stays) {
            home.close();
        }
        if how == Leaving::LogOut {
            let target = if self.ends.is_some() {
                None
            } else {
                Some(self.user())
            };
            self.tray.broadcast(target, KeyCode::SessionEnd, 0, 0);
            self.tray_user = None;
            let user = self.user();
            self.change_notices(|n| n.forget_user(user));
            self.say_farewell(self.ends);
        }
        self.screen.change(self.screen.area);
    }

    /// Ends the programs that were asked and are still running, and logs out.
    fn finish_leaving(&mut self, now: u64) {
        let Some((how, start)) = self.leaving else {
            return;
        };
        let windows = self.windows.iter().chain([&self.home]).flatten();
        let pids = windows.filter(|w| w.closing && !w.gone);
        let pids = pids.map(|w| w.pid as usize);
        let mut remaining = [0; MAX_WINDOWS + 1];
        let mut count = 0;
        for pid in pids {
            remaining[count] = pid;
            count += 1;
        }
        if count > 0 && now < start + LOG_OUT_MS {
            return;
        }
        // Long enough to read what happens.
        if how == Leaving::LogOut && self.ends.is_none() && now < start + FAREWELL_MIN_MS {
            return;
        }
        for pid in &remaining[..count] {
            let _ = libdelta::end_process(*pid);
            self.remove(*pid as u64);
        }
        if how == Leaving::LogOut {
            // It can run without a window.
            for child in self.children.iter().flatten() {
                if &*child.argument == WAYLAND && (self.ends.is_some() || child.user == self.user())
                {
                    let _ = libdelta::end_process(child.pid);
                }
            }
        }
        let left = match how {
            _ if self.ends.is_some() => fs::log_out_all(),
            Leaving::LogOut => fs::log_out(),
            Leaving::Lock | Leaving::Switch => fs::lock(),
        };
        if let Err(code) = left {
            println!("[screen] Logging out failed: error {code}");
        }
        self.leaving = None;
        match self.ends.take() {
            // The settings of the account stay until the end, also its sounds.
            Some(end) => {
                self.session = None;
                self.play_end(end);
            }
            None => self.reload(0),
        }
    }

    /// The power button of the computer. Holding it for some seconds always switches it off.
    fn press_button(&mut self) {
        // Some computers report one press twice (also when it is let go). A second lock would
        // play the sound of logging out again, which cuts off the first one.
        let now = uptime_ms();
        if now < self.last_button + BUTTON_REPEAT_MS {
            return;
        }
        self.last_button = now;
        match self.button {
            Button::Lock if self.locked() => {}
            Button::Lock if self.session.is_some() => self.leave(Leaving::Lock),
            Button::Off => self.end(End::Off),
            Button::Lock | Button::Nothing => {}
        }
    }

    /// Switches off or restarts, after logging out without its sound.
    fn end(&mut self, end: End) {
        if self.end.is_some() || self.ends.is_some() {
            return;
        }
        // The first start may have chosen a language that is new here.
        settings::load();
        // Accounts behind the login screen may still have programs.
        let alone = self.session.is_none() && self.windows.iter().flatten().next().is_none();
        if alone && self.leaving.is_none() {
            return self.play_end(end);
        }
        self.ends = Some(end);
        // The way out may have been chosen for another reason, which is not enough now.
        self.leaving = None;
        self.leave(Leaving::LogOut);
    }

    fn play_end(&mut self, end: End) {
        self.say_farewell(Some(end));
        sound::play(Sound::Shutdown);
        self.end = Some((end, uptime_ms()));
        self.screen.change(self.screen.area);
    }

    /// Called when the last sound has ended.
    fn finish(&mut self, end: End) {
        match end {
            End::Restart => drop(reboot()),
            End::Off if power_off().is_err() => {
                self.end = Some((End::Failed, uptime_ms()));
                self.say_farewell(Some(End::Failed));
                self.screen.change(self.screen.area);
            }
            End::Off | End::Failed => {}
        }
    }

    fn open(&mut self, name: &str) {
        if let Err(code) = self.launch(name, "") {
            println!("[screen] {name} did not start: error {code}");
        }
    }

    fn read_input(&mut self) {
        let Ok(input) = service_lookup(SVC_KBD) else {
            return;
        };
        while let Ok(reply) = port_call(input, &IpcMessage::new(MSG_KBD_READ))
            && let Some(key) = unpack_msg::<KbdPacket>(&reply)
            && key.kind != 0
        {
            self.key(KeyCode::from_u8(key.kind), key.ch);
        }
        while let Ok(reply) = port_call(input, &IpcMessage::new(MSG_KBD_POINTER))
            && let Some(report) = unpack_msg::<PointerPacket>(&reply)
            && report.flags & POINTER_FLAG_REPORT != 0
        {
            self.move_pointer(&report);
        }
    }

    /// Keys going down and up go only to the focused window, if it asked for them, and never while
    /// a menu is open. A window that loses them hears that every key is up.
    fn raw_key(&mut self, key: KeyCode, ch: u8) {
        let target = match self.menu {
            Menu::None if !self.locked() && !self.is_guarded() => {
                self.focused().filter(|w| w.raw_keys).map(|w| w.number)
            }
            _ => None,
        };
        if self.raw_keys_owner != target {
            self.release_raw_keys();
        }
        if let Some(window) = target.and_then(|_| self.focused()) {
            window.send(Event::key(key, ch));
            self.raw_keys_owner = target;
        }
    }

    /// The window that got the last key going down or up hears that all are up.
    fn release_raw_keys(&mut self) {
        if let Some(owner) = self.raw_keys_owner.take() {
            let mut windows = self.windows.iter_mut().flatten();
            if let Some(window) = windows.find(|w| w.number == owner) {
                window.send(Event::key(KeyCode::KeyUp, 0));
            }
        }
    }

    fn key(&mut self, key: KeyCode, ch: u8) {
        if matches!(key, KeyCode::KeyDown | KeyCode::KeyUp) {
            return self.raw_key(key, ch);
        }
        if key == KeyCode::Volume {
            return self
                .tray
                .broadcast(Some(self.user()), KeyCode::Volume, u32::from(ch), 0);
        }
        if key == KeyCode::Media {
            // The player that was used last, wherever it is.
            let windows = self.windows.iter_mut().flatten();
            let player = windows
                .filter(|w| w.media_keys && !w.away && !w.gone)
                .max_by_key(|w| w.used);
            if let Some(player) = player {
                player.send(Event::key(key, ch));
            }
            return;
        }
        if key == KeyCode::Brightness {
            // Its driver tells the new brightness later.
            if let Ok(power) = service_lookup(SVC_POWER) {
                let ask = BrightnessPacket {
                    change: ch,
                    ..BrightnessPacket::default()
                };
                let _ = port_send(power, &pack_msg(MSG_POWER_BRIGHTNESS, &ask));
            }
            return;
        }
        if self.is_guarded() {
            return self.guard_key(key, ch);
        }
        if key == KeyCode::CtrlAltDel {
            // Behind the lock screen there is nothing to choose.
            if !self.locked() {
                let open = matches!(self.menu, Menu::Security(_));
                self.set_menu(if open { Menu::None } else { Menu::Security(0) });
            }
            return;
        }
        if self.locked() {
            if let Some(window) = self.active() {
                window.send(Event::key(key, ch));
            }
            return;
        }
        if matches!(self.grab, Grab::File(..)) && key == KeyCode::Esc {
            self.grab = Grab::None;
            return self.screen.change(self.screen.area);
        }
        match key {
            KeyCode::Super => {
                let open = matches!(self.menu, Menu::Start(_));
                return self.set_menu(if open { Menu::None } else { Menu::Start(0) });
            }
            KeyCode::SuperLetter if ch == b'l' => {
                if self.session.is_some() && !self.locked() {
                    self.leave(Leaving::Lock);
                }
                return;
            }
            KeyCode::SuperLetter if ch == b'e' => {
                return self.tray.broadcast(
                    Some(self.user()),
                    KeyCode::SuperLetter,
                    u32::from(ch),
                    0,
                );
            }
            KeyCode::SuperLetter if ch == b'n' => return self.toggle_notices(),
            KeyCode::SuperLetter => return,
            _ if self.menu == Menu::Notices => {
                if matches!(key, KeyCode::Esc | KeyCode::Enter) {
                    self.set_menu(Menu::None);
                }
                return;
            }
            KeyCode::F2 if self.menu_key => {
                let open = matches!(self.menu, Menu::System(_));
                return self.set_menu(if open { Menu::None } else { Menu::System(0) });
            }
            _ => {}
        }
        let (selected, count) = match self.menu {
            Menu::None | Menu::Notices => (0, 0),
            Menu::Start(selected) => (selected, self.start_count()),
            Menu::System(selected)
            | Menu::Bar(_, selected)
            | Menu::Dock(_, selected)
            | Menu::Tray(_, selected)
            | Menu::App(selected)
            | Menu::Security(selected) => (selected, self.labels(self.menu).1),
        };
        if count > 0 {
            let columns = match self.menu {
                Menu::Start(_) => shell::start_columns_for(self.screen.area),
                _ => 1,
            };
            // The menus beside this one.
            let step = match key {
                KeyCode::Left => -1,
                KeyCode::Right => 1,
                _ => 0,
            };
            let alone = matches!(
                self.menu,
                Menu::Dock(..) | Menu::Tray(..) | Menu::App(_) | Menu::Security(_)
            );
            if columns == 1 && step != 0 && !alone {
                let current = match self.menu {
                    Menu::Bar(bar, _) => bar as isize + 1,
                    _ => 0,
                };
                let tabs = self.tabs().iter().filter(|tab| !tab.is_empty()).count() as isize;
                return match (current + step).rem_euclid(tabs + 1) {
                    0 => self.set_menu(Menu::System(0)),
                    tab => self.set_menu(Menu::Bar(tab as usize - 1, 0)),
                };
            }
            let selected = match key {
                KeyCode::Up if columns > 1 && selected >= columns => selected - columns,
                KeyCode::Down if columns > 1 => (selected + columns).min(count - 1),
                KeyCode::Up | KeyCode::Left => selected.checked_sub(1).unwrap_or(count - 1),
                KeyCode::Down | KeyCode::Right | KeyCode::Tab => (selected + 1) % count,
                KeyCode::Enter => return self.choose(self.menu),
                // Out of the folder first.
                KeyCode::Esc | KeyCode::Backspace
                    if matches!(self.menu, Menu::Start(_)) && shell::in_folder() =>
                {
                    let old_cover = self.menu_cover(self.menu);
                    let from = shell::folder();
                    shell::open_folder(shell::Folder::Main);
                    self.refresh_user_apps();
                    self.start_glass.forget();
                    self.screen.change_top(old_cover);
                    self.screen.change_top(self.menu_cover(Menu::Start(0)));
                    // The tile of the folder: that of Linux is the first one after the programs.
                    let tile = match from {
                        shell::Folder::Linux => shell::FOLDER + 1,
                        _ => shell::FOLDER,
                    };
                    return self.set_menu(Menu::Start(tile.min(self.start_count() - 1)));
                }
                KeyCode::Esc => return self.set_menu(Menu::None),
                _ => return,
            };
            return self.set_menu(match self.menu {
                Menu::System(_) => Menu::System(selected),
                Menu::Bar(bar, _) => Menu::Bar(bar, selected),
                Menu::Dock(slot, _) => Menu::Dock(slot, selected),
                Menu::Tray(tray, _) => Menu::Tray(tray, selected),
                Menu::App(_) => Menu::App(selected),
                Menu::Security(_) => Menu::Security(selected),
                _ => Menu::Start(selected),
            });
        }
        match key {
            KeyCode::AltTab => self.next_window(),
            KeyCode::CtrlQ => self.close_focused(),
            _ => {
                if key == KeyCode::Esc
                    && let Some(window) = self.focused()
                    && window.pointer_locked
                {
                    window.pointer_locked = false;
                }
                if let Some(window) = self.active() {
                    window.send(Event::key(key, ch));
                }
            }
        }
    }

    /// First item in the menu of a dock slot.
    fn open_or_close(&mut self, slot: usize) {
        let windows: [bool; MAX_WINDOWS] = core::array::from_fn(|i| self.in_slot(i, slot));
        if !windows.contains(&true) {
            return self.press_slot(slot);
        }
        for (index, _) in windows.iter().enumerate().filter(|window| *window.1) {
            self.close(index);
        }
    }

    fn close_focused(&mut self) {
        if let Some(index) = self.focus() {
            self.close(index);
        }
    }

    fn close(&mut self, index: usize) {
        if let Some(window) = &mut self.windows[index] {
            if window.flags & DESKTOP_ASKS_CLOSE != 0 {
                return window.send(Event::key(KeyCode::CloseWindow, 0));
            }
            window.close();
            window.motion = Some(window::Motion::new(uptime_ms(), true, None));
            sound::play(Sound::Close);
            self.screen.change(self.screen.area);
        }
    }

    fn move_pointer(&mut self, report: &PointerPacket) {
        let screen = self.screen.area;
        let touchpad = report.flags & POINTER_FLAG_TOUCHPAD != 0;
        // A tablet, or the mouse of the computer that runs this virtual machine.
        let place = (report.flags & POINTER_FLAG_ABSOLUTE != 0).then(|| {
            let at = |way: i16, size: i32| {
                (i32::from(way) * (size - 1) + POINTER_ABS_MAX / 2) / POINTER_ABS_MAX
            };
            (at(report.x, screen.w), at(report.y, screen.h))
        });
        let (dx, dy) = match place {
            Some((x, y)) => {
                let (old_x, old_y) = self.last_place.replace((x, y)).unwrap_or((x, y));
                (x - old_x, y - old_y)
            }
            None => self.motion[usize::from(touchpad)].step(report.x.into(), report.y.into()),
        };
        // Moving one device does not release the buttons of another.
        let device = match place {
            Some(_) => 2,
            None => usize::from(touchpad),
        };
        self.held[device] = report.buttons;
        let buttons = self.held.iter().fold(0, |all, held| all | held);
        let pressed = buttons & !self.buttons;
        let released = self.buttons & !buttons;
        self.buttons = buttons;

        if self.pointer_locked()
            && let Some(index) = self.focus()
            && let Some(window) = &mut self.windows[index]
        {
            let cx = window.content.x + window.content.w / 2;
            let cy = window.content.y + window.content.h / 2;
            self.pointer = Some((cx, cy));
            if dx != 0 || dy != 0 {
                window.send(Event {
                    kind: KeyCode::PointerDrag,
                    ch: buttons,
                    x: dx,
                    y: dy,
                });
            }
            if pressed != 0 {
                window.send(Event {
                    kind: KeyCode::PointerClick,
                    ch: pressed,
                    x: window.content.w / 2,
                    y: window.content.h / 2,
                });
            }
            if released != 0 {
                window.send(Event {
                    kind: KeyCode::PointerRelease,
                    ch: released,
                    x: window.content.w / 2,
                    y: window.content.h / 2,
                });
            }
            if report.wheel != 0 {
                window.send(Event {
                    kind: KeyCode::Scroll,
                    ch: report.wheel as u8,
                    x: window.content.w / 2,
                    y: window.content.h / 2,
                });
            }
            return;
        }

        let (old_x, old_y) = self.pointer.unwrap_or((screen.w / 2, screen.h / 2));
        let (x, y) = place.unwrap_or((old_x + dx, old_y + dy));
        let (x, y) = (x.clamp(0, screen.w - 1), y.clamp(0, screen.h - 1));
        if self.pointer != Some((x, y)) {
            self.pointer = Some((x, y));
        }
        if self.is_guarded() {
            let moved = (x, y) != (old_x, old_y);
            return self.guard_pointer((x, y), (pressed, released), report.wheel, moved);
        }

        match self.grab {
            Grab::Move(number, from_x, from_y) => {
                self.drag(number, x - from_x, y - from_y);
                self.update_snap_preview(number, x, y);
            }
            Grab::Resize(number, edge, from, start) => {
                self.resize(number, edge, x - from.0, y - from.1, start);
            }
            Grab::Content(number) if (x, y) != (old_x, old_y) => {
                self.send_pointer_to(number, KeyCode::PointerDrag, buttons, x, y);
            }
            Grab::File(..) => {
                self.screen.change(shell::dragged_area(old_x, old_y));
                self.screen.change(shell::dragged_area(x, y));
            }
            Grab::StartTile(_, sx, sy) => {
                if ((x - sx).abs() > 8 || (y - sy).abs() > 8)
                    && let Some(Menu::Start(hover)) = self.menu_entry(x, y)
                    && hover < shell::start_apps().len()
                {
                    self.set_menu(Menu::Start(hover));
                }
            }
            Grab::None if (x, y) != (old_x, old_y) && self.menu == Menu::None => {
                let under = self.window_at(x, y);
                let menu = under.and_then(|i| self.windows[i].as_ref());
                if let Some(menu) = menu.filter(|w| w.parent.is_some()) {
                    let number = menu.number;
                    self.send_pointer_to(number, KeyCode::PointerDrag, 0, x, y);
                } else if under == self.focus() && self.active().is_some_and(|w| w.hovers) {
                    self.send_pointer(KeyCode::PointerDrag, 0, x, y);
                }
            }
            _ => {}
        }
        if released != 0 {
            match core::mem::replace(&mut self.grab, Grab::None) {
                Grab::Move(number, ..) => {
                    if let Some(zone) = self.snap.take() {
                        let preview = self.snap_rect(zone, false);
                        self.screen.change_top(preview);
                        self.apply_snap(number, zone);
                    }
                }
                Grab::Content(number) => {
                    self.send_pointer_to(number, KeyCode::PointerRelease, released, x, y);
                }
                Grab::File(path, ..) => self.drop_file(path, x, y),
                Grab::StartTile(from, sx, sy) => {
                    let dragged = (x - sx).abs() > 8 || (y - sy).abs() > 8;
                    if dragged {
                        if let Some(Menu::Start(to)) = self.menu_entry(x, y)
                            && to < shell::start_apps().len()
                            && to != from
                        {
                            self.start_order.move_tile(from, to);
                            self.start_order.save();
                            self.set_menu(Menu::Start(to));
                            self.screen.change_top(self.menu_cover(Menu::Start(to)));
                        }
                    } else {
                        self.choose(Menu::Start(from));
                    }
                }
                _ => {}
            }
        }
        if pressed != 0 {
            // A tablet can press where the pointer has not been before.
            self.hover(x, y);
            self.press(pressed, x, y);
        }
        if report.wheel != 0 && self.menu == Menu::Notices {
            let user = self.user();
            self.change_notices(|n| n.scroll(screen, user, report.wheel.into()));
        } else if report.wheel != 0
            && let Some(window) = match self.window_at(x, y) {
                Some(index) => self.windows[index].as_mut(),
                None => self.home.as_mut(),
            }
        {
            window.send(Event {
                kind: KeyCode::Scroll,
                ch: report.wheel as u8,
                x: x - window.content.x,
                y: y - window.content.y,
            });
        }
        self.hover(x, y);
    }

    fn drag_file(&mut self, sender: u64, request: &DesktopPacket) -> Result<DesktopPacket> {
        let (x, y) = self.pointer.ok_or(errno::EPERM)?;
        if self.active().is_none_or(|window| window.pid != sender) {
            return Err(errno::EPERM);
        }
        let icon = match request.arg {
            LAUNCH_FOLDER => &icons::FOLDER,
            LAUNCH_TEXT => &icons::TEXT,
            LAUNCH_PROGRAM => &icons::APP,
            LAUNCH_SOUND => &icons::SOUND,
            LAUNCH_PICTURE => &icons::PICTURE,
            _ => &icons::FILE,
        };
        let path = Text::from(request.text_str());
        if self.buttons & pointer_btn::LEFT == 0 {
            // The button was released before the program has asked.
            self.drop_file(path, x, y);
        } else {
            self.grab = Grab::File(path, icon, request.width);
            self.screen.change(shell::dragged_area(x, y));
        }
        Ok(DesktopPacket::empty())
    }

    /// Gives the file to the window at this point, or to the icons on the desktop.
    fn drop_file(&mut self, path: Text<64>, x: i32, y: i32) {
        self.screen.change(shell::dragged_area(x, y));
        let screen = self.screen.area;
        if self.dock.area().contains(x, y) || shell::topbar_area(screen).contains(x, y) {
            return;
        }
        match self.window_at(x, y) {
            Some(index) => self.raise(index),
            None => {
                self.home_active = true;
                self.screen.change(screen);
            }
        }
        if let Some(window) = self.active() {
            window.dropped = path;
            self.send_pointer(KeyCode::Drop, 0, x, y);
        }
    }

    /// The window of this program follows the pointer.
    fn hold(&mut self, sender: (u64, u8), edges: u32) -> Result<DesktopPacket> {
        let (x, y) = self.pointer.ok_or(errno::EPERM)?;
        let held = self.buttons & pointer_btn::LEFT != 0;
        let window = self.focused().filter(|window| window.is(sender));
        let window = window.ok_or(errno::EPERM)?;
        let has = |edge: u32| i32::from(edges & edge != 0);
        let edge = Edge {
            x: has(DESKTOP_HOLD_RIGHT) - has(DESKTOP_HOLD_LEFT),
            y: has(DESKTOP_HOLD_BOTTOM),
        };
        let (number, outer, content) = (window.number, window.outer(), window.content);
        if !held {
            return Ok(DesktopPacket::empty());
        }
        if edges == 0 {
            self.grab = Grab::Move(number, x - outer.x, y - outer.y);
        } else if window.resizable && (edge.x, edge.y) != (0, 0) {
            window.start_resize(edge.x < 0);
            self.grab = Grab::Resize(number, edge, (x, y), content);
        }
        Ok(DesktopPacket::empty())
    }

    /// A program says how the pointer looks over one of its windows.
    fn set_pointer(&mut self, owner: (u64, u8), packet: &DesktopPacket) -> Result<DesktopPacket> {
        let edge = |x, y| Shape::Edge(Edge { x, y });
        let mut windows = self.windows.iter_mut().flatten();
        let window = windows.find(|w| w.is(owner) && w.sub > 0);
        let window = window.ok_or(errno::ENOENT)?;
        window.pointer = match packet.arg {
            POINTER_LOOK_ARROW => Shape::Program(Pointer::Arrow),
            POINTER_LOOK_TEXT => Shape::Program(Pointer::Text),
            POINTER_LOOK_HAND => Shape::Program(Pointer::Hand),
            POINTER_LOOK_HIDDEN => Shape::Hidden,
            POINTER_LOOK_MOVE => Shape::Move,
            POINTER_LOOK_ACROSS => edge(1, 0),
            POINTER_LOOK_DOWN => edge(0, 1),
            POINTER_LOOK_FALLING => edge(1, 1),
            POINTER_LOOK_RISING => edge(-1, 1),
            POINTER_LOOK_IMAGE => {
                let mut memory = Shm::open(packet.shm_id as usize)?;
                if memory.len() < POINTER_IMAGE_SIZE * POINTER_IMAGE_SIZE * 4 {
                    return Err(errno::EINVAL);
                }
                let hot = (packet.width, packet.height);
                self.picture.set(pixels(&mut memory), hot);
                Shape::Image(self.picture.number)
            }
            _ => return Err(errno::EINVAL),
        };
        Ok(DesktopPacket::empty())
    }

    /// Moves a window so that its title bar starts here.
    fn drag(&mut self, number: u32, x: i32, y: i32) {
        let screen = self.screen.area;
        let lowest = screen.h - self.dock.space() - TITLE_HEIGHT;
        let Some(index) = self.numbered(number) else {
            return;
        };
        let Some(window) = &mut self.windows[index] else {
            return;
        };
        let (old, before) = (window.outer(), window.covered());
        window.content.x += x.clamp(80 - old.w, screen.w - 80) - old.x;
        window.content.y += y.clamp(TOPBAR_HEIGHT, lowest) - old.y;
        let new = window.outer();
        if old != new {
            let both = before.union(window.covered());
            self.screen.change(both);
            // Hints stay where they are in the window.
            for menu in self.windows.iter_mut().flatten() {
                if menu.parent == Some(number) {
                    self.screen.change(menu.covered());
                    menu.content.x += new.x - old.x;
                    menu.content.y += new.y - old.y;
                    self.screen.change(menu.covered());
                }
            }
        }
    }

    fn snap_rect(&self, zone: SnapZone, borderless: bool) -> Rect {
        let room = self.room(borderless);
        match zone {
            SnapZone::Left => Rect::new(room.x, room.y, room.w / 2, room.h),
            SnapZone::Right => Rect::new(room.x + room.w / 2, room.y, room.w - room.w / 2, room.h),
            SnapZone::Maximize => self.full_room(borderless),
        }
    }

    fn update_snap_preview(&mut self, number: u32, x: i32, y: i32) {
        let window = self.numbered(number).and_then(|i| self.windows[i].as_ref());
        let resizable = window.is_some_and(|w| w.resizable);
        let screen = self.screen.area;
        let next = if !resizable {
            None
        } else if x <= 6 {
            Some(SnapZone::Left)
        } else if x >= screen.w - 7 {
            Some(SnapZone::Right)
        } else if y <= TOPBAR_HEIGHT + 4 {
            Some(SnapZone::Maximize)
        } else {
            None
        };
        if next != self.snap {
            if let Some(old) = self.snap {
                self.screen.change_top(self.snap_rect(old, false));
            }
            self.snap = next;
            if let Some(new) = next {
                self.screen.change_top(self.snap_rect(new, false));
            }
        }
    }

    fn apply_snap(&mut self, number: u32, zone: SnapZone) {
        let Some(index) = self.numbered(number) else {
            return;
        };
        if zone == SnapZone::Maximize {
            self.fill(index);
            return;
        }
        let borderless = self.windows[index].as_ref().is_some_and(|w| w.borderless);
        let target = self.snap_rect(zone, borderless);
        if let Some(window) = &mut self.windows[index] {
            let old = window.covered();
            let top_pad = if borderless { 0 } else { TITLE_HEIGHT };
            let side_pad = if borderless { 0 } else { 1 };
            window.content.x = target.x + side_pad;
            window.content.y = target.y + top_pad;
            let cw = (target.w - 2 * side_pad).max(MIN_WIDTH);
            let ch = (target.h - top_pad - side_pad).max(MIN_HEIGHT);
            window.resize(cw, ch);
            self.screen.change(old.union(window.covered()));
            sound::play(Sound::Maximize);
        }
    }

    /// Moves an edge of a window, which had the place `start`.
    fn resize(&mut self, number: u32, edge: Edge, x: i32, y: i32, start: Rect) {
        let Some(index) = self.numbered(number) else {
            return;
        };
        let borderless = self.windows[index].as_ref().is_some_and(|w| w.borderless);
        let room = self.room(borderless);
        let size = |size: i32, change: i32, least: i32, most: i32| match change {
            0 => size,
            change => (size + change).clamp(least.min(most), most),
        };
        let width = size(start.w, x * edge.x, MIN_WIDTH, room.w);
        let height = size(start.h, y * edge.y, MIN_HEIGHT, room.h);
        if let Some(window) = &mut self.windows[index] {
            window.resize(width, height);
        }
    }

    fn send_pointer(&mut self, kind: KeyCode, buttons: u8, x: i32, y: i32) {
        if let Some(number) = self.active().map(|window| window.number) {
            self.send_pointer_to(number, kind, buttons, x, y);
        }
    }

    fn send_pointer_to(&mut self, number: u32, kind: KeyCode, buttons: u8, x: i32, y: i32) {
        let window = match self.numbered(number) {
            Some(index) => self.windows[index].as_mut(),
            None => self.home.as_mut().filter(|_| number == 0),
        };
        if let Some(window) = window {
            let (x, y) = (x - window.content.x, y - window.content.y);
            let ch = buttons;
            window.send(Event { kind, ch, x, y });
        }
    }

    fn window_at(&self, x: i32, y: i32) -> Option<usize> {
        let hit = |w: &Option<Window>| {
            w.as_ref()
                .is_some_and(|w| w.visible() && w.part(x, y).is_some())
        };
        self.windows.iter().rposition(hit)
    }

    fn press(&mut self, buttons: u8, x: i32, y: i32) {
        let screen = self.screen.area;
        let right = buttons & pointer_btn::RIGHT != 0;
        let under = self.window_at(x, y).and_then(|i| self.windows[i].as_ref());
        let under =
            under.filter(|w| self.menu == Menu::None && w.part(x, y) == Some(Part::Content));
        let under = under.map(|w| (w.number, w.parent.is_some(), self.root(w)));
        let focus = self.focus().and_then(|i| self.windows[i].as_ref());
        let focus = focus.map(|w| w.number);
        // A program closes its menus itself after a click in one of its windows.
        if under.is_none_or(|(_, _, root)| Some(root) != focus) {
            self.close_popups();
        }
        if !self.locked()
            && let Some(hit) = self.notifs.toast_at(screen, self.user(), x, y)
        {
            return self.press_notice(hit, false);
        }
        if self.menu == Menu::Notices {
            if let Some(hit) = self.notifs.panel_at(screen, self.user(), x, y) {
                self.press_notice(hit, true);
            } else if !self.menu_area(self.menu).contains(x, y) {
                self.set_menu(Menu::None);
            }
            return;
        }
        if self.menu != Menu::None {
            return match self.menu_entry(x, y) {
                Some(Menu::Start(index)) if right => {
                    let built_in = shell::start_apps();
                    if index < built_in.len() {
                        let app = if shell::in_folder() {
                            built_in.start + index
                        } else {
                            self.start_order.app_at(index)
                        };
                        if app != shell::FOLDER {
                            self.pin(app);
                        }
                    }
                }
                Some(Menu::Start(index))
                    if !right && !shell::in_folder() && index < shell::start_apps().len() =>
                {
                    self.grab = Grab::StartTile(index, x, y);
                }
                Some(entry) => self.choose(entry),
                None if self.menu_area(self.menu).contains(x, y) => {}
                None => self.set_menu(Menu::None),
            };
        }
        if let Some((number, true, _)) = under {
            self.grab = Grab::Content(number);
            return self.send_pointer_to(number, KeyCode::PointerClick, buttons, x, y);
        }
        if !self.locked() && shell::topbar_area(screen).contains(x, y) {
            let title = self.app_title();
            if notify::bell_area(screen).contains(x, y) {
                self.toggle_notices();
            } else if let Some((pid, _)) = self.tray.at(screen, self.user(), x, y) {
                if self.tray.has_menu(pid) {
                    let open = matches!(self.menu, Menu::Tray(p, _) if p == pid);
                    self.set_menu(if open { Menu::None } else { Menu::Tray(pid, 0) });
                } else {
                    self.tray.send(pid, KeyCode::PointerClick, 0, 0);
                }
            } else if !title.is_empty() && shell::title_area(&title).contains(x, y) {
                let open = matches!(self.menu, Menu::App(_));
                self.set_menu(if open { Menu::None } else { Menu::App(0) });
            } else if shell::logo_area().contains(x, y) {
                self.set_menu(Menu::System(0));
            } else if let Some(bar) = self.tab_at(x, y) {
                self.set_menu(Menu::Bar(bar, 0));
            }
            return;
        }
        if !self.locked() && self.dock.area().contains(x, y) {
            match self.slot {
                Some(0) | None if right => {}
                Some(slot) if right => {
                    let name = self.slot_name(slot);
                    self.screen.change(self.dock.label_area(slot, &name));
                    self.set_menu(Menu::Dock(slot, 0));
                }
                Some(slot) => self.press_slot(slot),
                None => {}
            }
            return;
        }
        let Some(index) = self.window_at(x, y) else {
            if self.setup {
                return;
            }
            if self.focus().is_some() {
                self.screen.change(screen);
            }
            self.home_active = true;
            self.grab = Grab::Content(0);
            return self.send_pointer(KeyCode::PointerClick, buttons, x, y);
        };
        if self.focus() != Some(index) {
            self.raise(index);
        }
        let Some(index) = self.focus() else { return };
        let Some(window) = &mut self.windows[index] else {
            return;
        };
        match window.part(x, y) {
            Some(Part::Content) => {
                self.grab = Grab::Content(window.number);
                self.send_pointer(KeyCode::PointerClick, buttons, x, y);
            }
            _ if buttons & pointer_btn::LEFT == 0 => {}
            Some(Part::Edge(edge)) => {
                window.start_resize(edge.x < 0);
                self.grab = Grab::Resize(window.number, edge, (x, y), window.content);
            }
            Some(Part::Title) => {
                let now = uptime_ms();
                let (number, time) = self.title_click;
                self.title_click = (window.number, now);
                if window.resizable && number == window.number && now - time < DOUBLE_CLICK_MS {
                    self.title_click.1 = 0;
                    return self.fill(index);
                }
                let outer = window.outer();
                self.grab = Grab::Move(window.number, x - outer.x, y - outer.y);
            }
            Some(_) if self.setup => {}
            Some(Part::Minimize) => self.minimize(index),
            Some(Part::Maximize) => self.fill(index),
            Some(Part::Close) => self.close_focused(),
            None => {}
        }
    }

    /// Only the first start or the accounts can be used.
    fn locked(&self) -> bool {
        self.setup || self.login || self.leaving.is_some()
    }

    /// Where a minimized window goes: its icon in the dock, or the middle of the lower edge.
    fn slot_place(&self, index: usize) -> Rect {
        let mut slots = 1..=self.dock.count;
        let screen = self.screen.area;
        match slots.find(|slot| self.in_slot(index, *slot)) {
            Some(slot) => self.dock.slot(slot),
            None => Rect::new(screen.w / 2 - 20, screen.h - 40, 40, 40),
        }
    }

    fn minimize(&mut self, index: usize) {
        self.close_popups();
        let slot = self.slot_place(index);
        if let Some(window) = &mut self.windows[index] {
            window.minimized = true;
            window.motion = Some(window::Motion::new(uptime_ms(), true, Some(slot)));
            sound::play(Sound::Minimize);
            self.screen.change(self.screen.area);
        }
    }

    /// Menu title at a point.
    fn tab_at(&self, x: i32, y: i32) -> Option<usize> {
        let tabs = self.tabs();
        let mut used = (0..shell::MAX_TABS).filter(|i| !tabs[*i].is_empty());
        used.find(|i| y < TOPBAR_HEIGHT && self.tab(*i).grow(3).contains(x, y))
    }

    /// Highlights what a click would choose.
    fn hover(&mut self, x: i32, y: i32) {
        // An open menu follows the pointer along the top bar.
        if matches!(self.menu, Menu::System(_) | Menu::Bar(..) | Menu::App(_)) && y < TOPBAR_HEIGHT
        {
            let system = shell::logo_area().contains(x, y);
            let title = self.app_title();
            let app = !title.is_empty() && shell::title_area(&title).contains(x, y);
            let other = match self.tab_at(x, y) {
                Some(bar) => Some(Menu::Bar(bar, 0)),
                None if app => Some(Menu::App(0)),
                None => system.then_some(Menu::System(0)),
            };
            let place = |menu| match menu {
                Menu::Bar(bar, _) => bar,
                Menu::App(_) => shell::MAX_TABS + 1,
                _ => shell::MAX_TABS,
            };
            if let Some(menu) = other.filter(|menu| place(*menu) != place(self.menu)) {
                self.set_menu(menu);
            }
        }
        if let Some(entry) = self.menu_entry(x, y)
            && entry != self.menu
        {
            self.set_menu(entry);
        }
        // The lowest line of the screen calls the dock, which stays as long as the pointer does.
        let called = y >= self.screen.area.h - 1 || self.dock.area().grow(8).contains(x, y);
        self.dock_called = called && (self.dock_called || matches!(self.grab, Grab::None));
        let slot = self.dock.hit(x, y).filter(|_| !self.popup_at(x, y));
        if slot != self.slot {
            for slot in [slot, self.slot].into_iter().flatten() {
                let name = self.slot_name(slot);
                self.screen.change(self.dock.label_area(slot, &name));
            }
            self.change_dock();
            self.slot = slot;
        }
        let window = self.window_at(x, y).and_then(|i| self.windows[i].as_ref());
        let hovered = window.and_then(|w| match w.part(x, y)? {
            part @ (Part::Close | Part::Maximize | Part::Minimize) => Some((w.number, part)),
            _ => None,
        });
        if hovered != self.hovered {
            for number in [hovered, self.hovered].into_iter().flatten().map(|h| h.0) {
                let mut windows = self.windows.iter().flatten();
                if let Some(window) = windows.find(|w| w.number == number) {
                    let outer = window.outer();
                    let title = Rect::new(outer.x, outer.y, outer.w, TITLE_HEIGHT);
                    self.screen.change(title);
                }
            }
            self.hovered = hovered;
        }
    }

    /// What the pointer looks like now.
    fn shape(&self) -> Shape {
        let arrow = Shape::Program(Pointer::Arrow);
        let hand = |clickable| Shape::Program(Pointer::hand(clickable));
        let Some((x, y)) = self.pointer else {
            return arrow;
        };
        if let Some(shape) = self.guard_shape() {
            return shape;
        }
        let program = |window: Option<&Window>| match window.map_or(arrow, |w| w.pointer) {
            // Another program has drawn its pointer since.
            Shape::Image(number) if number != self.picture.number => arrow,
            shape => shape,
        };
        let active = match self.focus() {
            Some(index) => self.windows[index].as_ref(),
            None => self.home.as_ref(),
        };
        match self.grab {
            Grab::Move(..) => return Shape::Move,
            Grab::Resize(_, edge, ..) => return Shape::Edge(edge),
            Grab::Content(0) => return program(self.home.as_ref()),
            Grab::Content(number) => {
                let index = self.numbered(number);
                return program(index.and_then(|i| self.windows[i].as_ref()));
            }
            Grab::File(..) | Grab::StartTile(..) => return arrow,
            Grab::None => {}
        }
        let over = self.popup_at(x, y);
        let bar = y < TOPBAR_HEIGHT && !self.locked() && !over;
        let (screen, user) = (self.screen.area, self.user());
        let notice = match self.menu {
            _ if self.locked() => None,
            Menu::Notices => self.notifs.panel_at(screen, user, x, y),
            _ => self.notifs.toast_at(screen, user, x, y),
        };
        if let Some(hit) = notice {
            return hand(!matches!(hit, Hit::Card(_)));
        }
        if bar
            && (notify::bell_area(screen).contains(x, y)
                || shell::logo_area().contains(x, y)
                || self.tab_at(x, y).is_some()
                || self.tray.at(self.screen.area, self.user(), x, y).is_some())
        {
            return hand(true);
        }
        if bar || self.menu != Menu::None {
            return hand(self.menu_entry(x, y).is_some());
        }
        if self.slot.is_some() && !self.locked() && !over {
            return hand(true);
        }
        let Some(index) = self.window_at(x, y) else {
            return program(active.filter(|_| self.focus().is_none()));
        };
        match self.windows[index].as_ref().and_then(|w| w.part(x, y)) {
            Some(Part::Edge(edge)) => Shape::Edge(edge),
            Some(Part::Content)
                if self.windows[index]
                    .as_ref()
                    .is_some_and(|w| w.parent.is_some()) =>
            {
                program(self.windows[index].as_ref())
            }
            Some(Part::Content) if self.focus() == Some(index) => program(active),
            Some(Part::Close | Part::Maximize | Part::Minimize) => hand(true),
            _ => arrow,
        }
    }

    fn draw(&mut self) {
        // Start keeps its background while it is open, because that can hardly be seen through it.
        let mut dock = self.dock_now();
        dock.hidden = self.dock_hidden();
        if dock != self.dock {
            // Its menu may be about a window that is closed.
            if matches!(self.menu, Menu::Dock(..)) {
                self.set_menu(Menu::None);
            }
            self.screen.change(self.dock.area());
            self.screen.change(dock.area());
            if let Some(slot) = self.slot.filter(|_| dock.hidden) {
                self.slot = None;
                let name = self.slot_name(slot);
                self.screen.change(self.dock.label_area(slot, &name));
            }
            self.dock = dock;
        }
        self.move_dock();
        let below = self.screen.take_below();
        if !below
            .intersect(shell::topbar_area(self.screen.area))
            .is_empty()
        {
            self.topbar_glass.forget();
        }
        if !below.intersect(self.moving.rest()).is_empty() {
            self.dock_glass.forget();
        }
        let live = match self.menu {
            Menu::None => false,
            Menu::Start(_) => self.start_glass_live,
            _ => true,
        };
        if live && !below.intersect(self.menu_area(self.menu)).is_empty() {
            self.start_glass.forget();
        }
        let mut areas = self.screen.take_changes();
        let visible = self.running
            && self.boot.is_none()
            && self.end.is_none()
            && self.ends.is_none()
            && !self.pointer_locked();
        let pointer = self.pointer.filter(|_| visible);
        let pointer = pointer.map(|(x, y)| (x, y, self.shape(), self.look));
        let pointer = pointer.filter(|drawn| drawn.2 != Shape::Hidden);
        let moved = self.shown.map(|shown| shown.0) != pointer;
        if !moved && areas.iter().all(|area| area.is_empty()) {
            return;
        }
        // Hardware cursor plane (Intel HD): moving the pointer needs zero framebuffer redraws.
        if self.screen.has_hw_cursor() {
            if let Some(drawn @ (x, y, shape, look)) = pointer {
                let (hot_x, hot_y) = match self.hw_cursor_shape {
                    Some((s, l, hx, hy)) if s == shape && l == look => (hx, hy),
                    _ => {
                        let (buf, hx, hy) = look.hw_bitmap(shape, &mut self.picture);
                        if self.screen.set_cursor_image(&buf, (hx, hy)) {
                            self.hw_cursor_shape = Some((shape, look, hx, hy));
                        }
                        (hx, hy)
                    }
                };
                if self.screen.has_hw_cursor() {
                    self.screen.move_cursor(x - hot_x, y - hot_y, true);
                    self.shown = Some((drawn, Rect::new(0, 0, 0, 0)));
                    for area in &mut areas {
                        if !area.is_empty() {
                            *area = self.with_glass(*area);
                            self.draw_area(*area);
                        }
                    }
                    self.screen.show(&areas);
                    return;
                }
            } else {
                let locked = self.pointer_locked();
                self.screen.hide_cursor(locked);
                self.shown = None;
                for area in &mut areas {
                    if !area.is_empty() {
                        *area = self.with_glass(*area);
                        self.draw_area(*area);
                    }
                }
                self.screen.show(&areas);
                return;
            }
        }
        let old = self.shown.take().map(|shown| shown.1);
        if let Some(old) = old {
            self.screen.canvas().restore(old, pixels(&mut self.under));
        }
        for area in &mut areas {
            if !area.is_empty() {
                *area = self.with_glass(*area);
                self.draw_area(*area);
            }
        }
        if let Some(drawn @ (x, y, shape, look)) = pointer {
            let area = look
                .area(x, y, shape, &self.picture)
                .intersect(self.screen.area);
            let mut canvas = self.screen.canvas();
            canvas.save(area, pixels(&mut self.under));
            look.draw(&mut canvas, x, y, shape, &mut self.picture);
            self.shown = Some((drawn, area));
        }
        if moved {
            for area in [old, self.shown.map(|shown| shown.1)].into_iter().flatten() {
                screen::add(&mut areas, area);
            }
        }
        self.screen.show(&areas);
    }

    /// Returns the topmost visible window index when a Game Mode window completely covers `area`
    /// with no menus, overlays, or drag previews above it (direct zero-overhead blit fast-path).
    fn direct_game_window(&self, area: Rect) -> Option<usize> {
        if self.locked()
            || self.boot.is_some()
            || self.end.is_some()
            || !self.running
            || self.menu != Menu::None
            || self.guard.is_some()
            || self.snap.is_some()
            || !self.moving.area().intersect(area).is_empty()
            || self.notifs.any(self.user())
            || !matches!(self.grab, Grab::None | Grab::Content(_))
        {
            return None;
        }
        let top = self
            .windows
            .iter()
            .rposition(|w| w.as_ref().is_some_and(Window::visible))?;
        let win = self.windows[top].as_ref()?;
        if win.game_mode && win.motion.is_none() && win.content.intersect(area) == area {
            Some(top)
        } else {
            None
        }
    }

    /// Adds the panels that this area touches and that need a new background, which is made from
    /// all that is below them.
    fn with_glass(&self, mut area: Rect) -> Rect {
        if self.direct_game_window(area).is_some() {
            return area.intersect(self.screen.area);
        }
        let topbar = shell::topbar_area(self.screen.area);
        let dock = match self.moving.area() {
            hidden if hidden.is_empty() => hidden,
            _ => self.moving.rest(),
        };
        let start = self.menu_area(self.menu);
        let panels = [
            (topbar, &self.topbar_glass),
            (dock, &self.dock_glass),
            (start, &self.start_glass),
        ];
        for (panel, glass) in panels.iter().chain(&panels) {
            if !glass.fits(*panel) && !panel.intersect(area).is_empty() {
                area = area.union(*panel);
            }
        }
        if self.start_glass.blur > 0 {
            let notifs = self.toasts();
            if !notifs.intersect(area).is_empty() {
                area = area.union(notifs);
            }
        }
        if let Some(zone) = self.snap
            && self.bar_blur > 0
        {
            let preview = self.snap_rect(zone, false).grow(-6);
            if !preview.intersect(area).is_empty() {
                area = area.union(preview);
            }
        }
        // Title bars and glass sidebars too, but not those below a window that covers everything here.
        for _ in 0..MAX_WINDOWS {
            let before = area;
            let windows = self.windows.iter().flatten().filter(|w| w.drawn());
            for window in windows.filter(|_| self.bar_blur > 0) {
                if window.visible() && window.solid().intersect(area) == area {
                    area = before;
                }
                if let Some(bar) = window.glass_bar(self.screen.area)
                    && !bar.intersect(area).is_empty()
                {
                    area = area.union(bar);
                }
                if let Some(side) = window.glass_side(self.screen.area)
                    && !side.intersect(area).is_empty()
                {
                    area = area.union(side);
                }
            }
            if area == before {
                break;
            }
        }
        area.intersect(self.screen.area)
    }

    fn draw_area(&mut self, area: Rect) {
        if let Some(top) = self.direct_game_window(area) {
            let mut canvas = self.screen.canvas();
            canvas.set_clip(area);
            if let Some(window) = &mut self.windows[top] {
                window.draw_content(&mut canvas, 0, &mut [], &mut []);
            }
            return;
        }
        let locked = self.locked();
        let screen = self.screen.area;
        let focus = self.focus();
        // Nothing below a window that covers everything can be seen.
        let covers = |w: &Option<Window>| {
            w.as_ref().is_some_and(|w| {
                w.visible() && w.motion.is_none() && w.solid().intersect(area) == area
            })
        };
        let lowest = self.windows.iter().rposition(covers);
        let dock = self.dock;
        let slots = dock.count;
        // The menu of the dock takes the place of the names.
        let names = !self.locked() && !matches!(self.menu, Menu::Dock(..));
        let label = self.slot.filter(|slot| *slot <= slots && names);
        let label = label.map(|slot| (slot, self.slot_name(slot)));
        let under = self.slot.map(|slot| self.slot_owner(slot));
        let menu_area = match self.menu_cover(self.menu).intersect(area) {
            visible if visible.is_empty() => Rect::new(0, 0, 0, 0),
            visible => visible,
        };
        // Start hides everything, except at its round corners.
        let inside = shell::inside(self.menu_area(self.menu));
        let hidden = matches!(self.menu, Menu::Start(_))
            && self.menu_start.is_none()
            && self.start_glass.fits(self.menu_area(self.menu))
            && inside.intersect(area) == area;
        let labels = self.labels(self.menu);
        let menu_place = self.menu_area(self.menu);
        let tabs = self.tabs();
        let user = self.user();
        let snap_box = self.snap.map(|zone| self.snap_rect(zone, false));
        let scratch = pixels(&mut self.scratch);
        let flight = pixels(&mut self.flight);
        let half = (screen.w * TITLE_HEIGHT) as usize;
        let (bar, bar_scratch) = pixels(&mut self.bars).split_at_mut(half);
        let radius = self.bar_blur;
        let mut canvas = self.screen.canvas();
        canvas.set_clip(area);
        if let Some((step, _)) = self.boot {
            return shell::boot(&mut canvas, screen, step);
        }
        if lowest.is_none() && !hidden {
            match self.home.as_mut().filter(|home| home.ready) {
                Some(home) => {
                    self.painted = wallpaper::Painted::default();
                    // Until its picture has the new size of the screen.
                    if home.content.intersect(screen) != screen {
                        canvas.fill(screen, 0);
                    }
                    home.draw_content(&mut canvas, 0, &mut [], &mut []);
                }
                None => {
                    self.painted.renew(screen, false);
                    self.painted.draw(&mut canvas, screen, None);
                }
            }
        }
        let windows = self.windows.iter_mut().enumerate();
        let first = if hidden {
            MAX_WINDOWS
        } else {
            lowest.unwrap_or(0)
        };
        for (i, window) in windows.skip(first) {
            let window = window.as_mut().filter(|w| w.drawn() && w.parent.is_none());
            let Some(window) = window else {
                continue;
            };
            let hovered = self.hovered.filter(|h| h.0 == window.number).map(|h| h.1);
            let frost = window::Frost {
                pixels: &mut *bar,
                scratch: &mut *bar_scratch,
                radius,
            };
            let focused = focus == Some(i);
            if focused
                && let Some(r) = snap_box
                && !r.intersect(area).is_empty()
            {
                let preview = r.grow(-6);
                if preview.w > 24 && preview.h > 24 {
                    if radius > 0
                        && preview.intersect(area) == preview
                        && canvas.frost(preview, 0xDCE6F5, (42, radius.min(8)), flight, scratch)
                    {
                        canvas.glass(preview, 10, flight);
                    } else {
                        canvas.rounded(preview, 10, 0xDCE6F5, 34);
                    }
                    canvas.outline(preview, 10, 0xE8EFFA);
                    canvas.outline(preview.grow(-1), 9, 0xB8C8E0);
                }
            }
            let outer = window.outer();
            let Some(pose) = window.pose(self.now) else {
                window.draw_shadow(&mut canvas, focused, outer, 255);
                window.draw(&mut canvas, focused, hovered, frost, flight, scratch);
                continue;
            };
            // Draws it where it belongs, and takes the picture from there.
            let known = outer.intersect(screen);
            if known.is_empty() {
                continue;
            }
            canvas.set_clip(screen);
            canvas.save(known, scratch);
            window.draw(&mut canvas, focused, hovered, frost, &mut [], &mut []);
            canvas.save(known, flight);
            canvas.restore(known, scratch);
            canvas.set_clip(area);
            window.draw_shadow(&mut canvas, focused, pose.area, pose.alpha);
            pose.draw(&mut canvas, flight, outer, known, window.radius());
        }
        if !self.running {
            return;
        }
        if let Some((end, _)) = self.end {
            if self.plain {
                shell::ending(&mut canvas, screen, end);
            }
            return;
        }
        if !locked && !shell::topbar_area(screen).intersect(area).is_empty() {
            let title = focus.and_then(|i| self.windows[i].as_ref());
            let title = title.map_or("", Window::program_name);
            let open = match self.menu {
                Menu::Bar(bar, _) => shell::Open::Tab(bar),
                Menu::Tray(tray, _) => shell::Open::Tray(tray),
                Menu::App(_) => shell::Open::App,
                _ => shell::Open::Nothing,
            };
            shell::topbar(
                &mut canvas,
                screen,
                title,
                &self.tray,
                user,
                &tabs,
                open,
                &mut self.topbar_glass,
                scratch,
            );
        }
        if !locked {
            let start = matches!(self.menu, Menu::Start(_));
            let glass = &mut self.dock_glass;
            let pictures = &self.pictures;
            self.moving
                .draw(&mut canvas, under, start, pictures, glass, scratch);
        }
        if let Some((slot, name)) = label {
            dock.draw_label(&mut canvas, slot, &name);
        }
        if !locked {
            let open = self.menu == Menu::Notices;
            self.notifs.draw_bell(&mut canvas, screen, user, open);
        }
        let menus = self.windows.iter_mut().flatten();
        for menu in menus.filter(|w| w.parent.is_some() && w.drawn()) {
            menu.draw_shadow(&mut canvas, true, menu.outer(), 255);
            menu.draw_content(&mut canvas, 0, &mut [], &mut []);
        }
        if self.menu_start.is_some() {
            canvas.save(menu_area, flight);
        }
        if matches!(self.menu, Menu::Security(_)) {
            canvas.tint(screen, 0, 140);
        }
        match self.menu {
            Menu::None => {}
            Menu::Notices => {
                shell::notices(&mut canvas, menu_place, &mut self.start_glass, scratch);
                self.notifs.draw_panel(&mut canvas, screen, user, self.now);
            }
            Menu::Start(selected) => {
                shell::start(
                    &mut canvas,
                    screen,
                    &self.start_order,
                    (&self.user_apps[..self.user_app_count], &self.pictures),
                    selected,
                    &mut self.start_glass,
                    scratch,
                );
            }
            Menu::System(selected)
            | Menu::Bar(_, selected)
            | Menu::Dock(_, selected)
            | Menu::Tray(_, selected)
            | Menu::App(selected)
            | Menu::Security(selected) => {
                let labels = &labels.all()[..labels.1];
                shell::popup(
                    &mut canvas,
                    menu_place,
                    labels,
                    selected,
                    &mut self.start_glass,
                    scratch,
                );
            }
        }
        if let Some(start) = self.menu_start {
            let part = (self.now.saturating_sub(start)).min(MOTION_MS) * 255 / MOTION_MS;
            canvas.fade(menu_area, flight, part as u8);
        }
        if let (Some((x, y)), Grab::File(_, icon, count)) = (self.pointer, self.grab) {
            shell::dragged(&mut canvas, icon, count, x, y);
        }
        if !locked && self.notifs.any(user) {
            let blur = self.start_glass.blur;
            self.notifs
                .draw(&mut canvas, screen, user, area, blur, flight, scratch);
        }
        if !locked
            && let Some(Launching { name, started, .. }) = self.launching
            && self.now.saturating_sub(started) >= LAUNCH_HINT_MS
        {
            let pill = launch_hint_rect(screen);
            if !pill.intersect(area).is_empty() {
                canvas.rounded(pill, 10, libdelta_ui::PANEL, 240);
                canvas.outline(pill, 10, libdelta_ui::ACCENT);
                let elapsed = self.now.saturating_sub(started);
                let ring = Rect::new(pill.x + 8, pill.y + (pill.h - 20) / 2, 20, 20);
                shell::busy(&mut canvas, ring, elapsed / 60);
                let mut text = Text::<96>::default();
                let name = shell::translated(&name);
                let _ = match elapsed {
                    // Long enough to wonder whether anything happens.
                    5000.. => write!(
                        text,
                        "{} {name}… {} s",
                        tr("Still starting", "Nadal uruchamiam:"),
                        elapsed / 1000
                    ),
                    _ => write!(text, "{} {name}…", tr("Starting", "Uruchamiam:")),
                };
                let pill = Rect::new(pill.x + 30, pill.y, pill.w - 38, pill.h);
                canvas.text_centered(&libdelta_ui::font::BOLD, pill, &text, libdelta_ui::TEXT);
            }
        }
        if let Some(guard) = &mut self.guard {
            guard.draw(&mut canvas, area.intersect(screen), self.now, flight);
        }
    }
}

fn launch_hint_rect(screen: Rect) -> Rect {
    let w = 340.min(screen.w - 24);
    Rect::new((screen.w - w) / 2, TOPBAR_HEIGHT + 10, w, 30)
}

/// How many accounts there are.
fn count_accounts() -> usize {
    let Ok(file) = fs::read(vfs_core::accounts::LIST) else {
        return 0;
    };
    let text = core::str::from_utf8(&file).unwrap_or("");
    vfs_core::accounts::all(text).count()
}
