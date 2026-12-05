//! Runs `hello` of the Deck edition, if it was built into `target/deck`, on a pretend kernel.

use compat_arm64::bridge::{Kernel, system_call};
use compat_arm64::cpu::{Cpu, Memory, Stop};
use compat_arm64::image::Image;
use delta_abi::{MSG_UART_WRITE, SyscallId, errno};

const STACK_TOP: u64 = 0x7000_0000;
const STACK_BYTES: usize = 256 * 1024;
const SHM: u64 = 0x2000_0000;

struct Guest {
    image: Image,
    program: Vec<u8>,
    stack: Vec<u8>,
    shm: Vec<u8>,
}

fn part(memory: &mut [u8], start: u64, address: u64, len: usize) -> Option<&mut [u8]> {
    let at = usize::try_from(address.checked_sub(start)?).ok()?;
    memory.get_mut(at..at.checked_add(len)?)
}

impl Memory for Guest {
    fn bytes(&mut self, address: u64, len: usize) -> Option<&mut [u8]> {
        if address >= self.image.start && address < self.image.end {
            part(&mut self.program, self.image.start, address, len)
        } else if address >= SHM && address < SHM + self.shm.len() as u64 {
            part(&mut self.shm, SHM, address, len)
        } else {
            part(
                &mut self.stack,
                STACK_TOP - STACK_BYTES as u64,
                address,
                len,
            )
        }
    }
}

#[derive(Default)]
struct Pretend {
    printed: String,
    exit: Option<usize>,
    calls: Vec<SyscallId>,
}

impl Kernel for Pretend {
    fn call(&mut self, id: SyscallId, args: [usize; 4]) -> isize {
        self.calls.push(id);
        // SAFETY: the bridge passes addresses of guest memory that hold the lengths it checked.
        let bytes =
            |at: usize, len: usize| unsafe { core::slice::from_raw_parts(at as *const u8, len) };
        match id {
            SyscallId::Exit => {
                self.exit = Some(args[0]);
                0
            }
            SyscallId::Yield => 0,
            SyscallId::ServiceLookup => match bytes(args[0], args[1]) {
                b"svc.uart" => 1,
                b"svc.vfs" => 2,
                _ => errno::ENOENT,
            },
            SyscallId::PortCall if args[0] == 1 => {
                let message = bytes(args[1], 128);
                assert_eq!(
                    u64::from_le_bytes(message[..8].try_into().unwrap()),
                    MSG_UART_WRITE
                );
                let len = u32::from_le_bytes(message[24..28].try_into().unwrap()) as usize;
                self.printed
                    .push_str(core::str::from_utf8(&message[32..32 + len]).unwrap());
                0
            }
            SyscallId::PortCall => errno::ENOENT,
            SyscallId::ShmCreate => {
                // SAFETY: the bridge passes the address of one `usize`.
                unsafe { (args[1] as *mut usize).write(SHM as usize) };
                7
            }
            SyscallId::ShmAllowPort | SyscallId::ShmUnmap => 0,
            _ => errno::ENOSYS,
        }
    }
}

#[test]
fn runs_hello_of_the_deck_edition() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../target/deck/aarch64-unknown-none/release/hello"
    );
    let Ok(elf) = std::fs::read(path) else {
        eprintln!("hello was not built, skipped");
        return;
    };
    let image = Image::of(&elf).unwrap();
    let mut program = vec![0; image.bytes()];
    image.load(&elf, &mut program).unwrap();
    let mut guest = Guest {
        image,
        program,
        stack: vec![0; STACK_BYTES],
        shm: vec![0; 64 * 1024],
    };
    let mut cpu = Cpu::new(image.entry, STACK_TOP);
    let mut kernel = Pretend::default();
    while kernel.exit.is_none() {
        match cpu.run(&mut guest, 10_000_000) {
            Stop::Svc(0) => system_call(&mut cpu, &mut guest, &mut kernel),
            stop => panic!("{stop:?} at {:#x} after {:?}", cpu.pc, kernel.calls),
        }
    }
    eprintln!("{} instructions, printed: {:?}", cpu.steps, kernel.printed);
    assert!(kernel.printed.contains("Running from .hsapp bundle!"));
    assert_eq!(kernel.exit, Some(0));
}
