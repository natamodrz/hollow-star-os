//! Passes system calls of AArch64 programs to the kernel. Both editions share the numbers and
//! the layout of messages, so only addresses change: guest memory may lie elsewhere in the
//! runner, and addresses written by the kernel are 32 bits wide on `x86`.

use delta_abi::{SyscallId, errno};

use crate::cpu::{Cpu, Memory};

/// The kernel of this computer. Addresses in `args` are addresses of the runner.
pub trait Kernel {
    fn call(&mut self, id: SyscallId, args: [usize; 4]) -> isize;
}

const MESSAGE: usize = 128;
const SYS_CAPS: usize = 64;
const MAX_NAME: usize = 64;
const MAX_ELF: usize = 8 * 1024 * 1024;

/// Runs the system call that `svc #0` asked for and puts the result into `x0`.
pub fn system_call(cpu: &mut Cpu, memory: &mut dyn Memory, kernel: &mut dyn Kernel) {
    let result = call(cpu, memory, kernel);
    cpu.x[0] = result as i64 as u64;
}

fn call(cpu: &Cpu, memory: &mut dyn Memory, kernel: &mut dyn Kernel) -> isize {
    use SyscallId as S;
    let Some(id) = SyscallId::from_raw(cpu.x[8] as usize) else {
        return errno::ENOSYS;
    };
    let raw = [cpu.x[0], cpu.x[1], cpu.x[2], cpu.x[3]];
    let mut numbers = [0usize; 4];
    for (number, value) in numbers.iter_mut().zip(raw) {
        let Ok(value) = usize::try_from(value) else {
            return errno::EINVAL;
        };
        *number = value;
    }
    let [a, b, c, d] = numbers;
    let mut address = |at: u64, len: usize| -> Option<usize> {
        if len == 0 {
            return Some(0);
        }
        memory
            .bytes(at, len)
            .map(|bytes| bytes.as_mut_ptr() as usize)
    };
    match id {
        S::Exit | S::Yield | S::GetPid | S::WaitPid | S::PowerControl | S::PortCreate => {
            kernel.call(id, [a, b, c, d])
        }
        S::ShmAllowPort | S::ShmUnmap | S::VmAllocate | S::VmProtect => {
            kernel.call(id, [a, b, c, d])
        }
        S::PortSend | S::PortReply => match address(raw[1], MESSAGE) {
            Some(message) => kernel.call(id, [a, message, 0, 0]),
            None => errno::EFAULT,
        },
        S::PortRecv => match address(raw[1], MESSAGE) {
            Some(message) => kernel.call(id, [a, message, c, 0]),
            None => errno::EFAULT,
        },
        S::PortCall => {
            let Some(request) = address(raw[1], MESSAGE) else {
                return errno::EFAULT;
            };
            match address(raw[2], MESSAGE) {
                Some(reply) => kernel.call(id, [a, request, reply, 0]),
                None => errno::EFAULT,
            }
        }
        S::ServiceRegister | S::ServiceLookup => match address(raw[0], b.min(MAX_NAME)) {
            Some(name) => kernel.call(id, [name, b.min(MAX_NAME), c, d]),
            None => errno::EFAULT,
        },
        S::SpawnElf => {
            if d > MAX_ELF {
                return errno::EINVAL;
            }
            let Some(name) = address(raw[0], b.min(MAX_NAME)) else {
                return errno::EFAULT;
            };
            match address(raw[2], d) {
                Some(elf) => kernel.call(id, [name, b.min(MAX_NAME), elf, d]),
                None => errno::EFAULT,
            }
        }
        S::GetSysCaps => {
            let mut caps = [0u64; SYS_CAPS / 8];
            let result = kernel.call(id, [caps.as_mut_ptr() as usize, 0, 0, 0]);
            if result >= 0 {
                let Some(target) = memory.bytes(raw[0], SYS_CAPS) else {
                    return errno::EFAULT;
                };
                for (chunk, value) in target.as_chunks_mut::<8>().0.iter_mut().zip(caps) {
                    chunk.copy_from_slice(&value.to_le_bytes());
                }
            }
            result
        }
        S::ShmCreate | S::ShmMap => {
            let mut written = 0usize;
            let result = kernel.call(id, [a, &raw mut written as usize, 0, 0]);
            if result >= 0 {
                let Some(target) = memory.bytes(raw[1], 8) else {
                    return errno::EFAULT;
                };
                target.copy_from_slice(&(written as u64).to_le_bytes());
            }
            result
        }
        // Hardware of the Raspberry Pi.
        _ => errno::ENOSYS,
    }
}
