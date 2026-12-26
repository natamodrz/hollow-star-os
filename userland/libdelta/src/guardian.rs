//! Guardian (`svc.guardian`): runs a command with the rights of the system after the administrator at
//! the computer agreed, and checks passwords for the login screen.

use delta_abi::{
    GuardianRequest, IPC_MAX_DATA, IpcMessage, MSG_GUARDIAN_CONFIRM, MSG_GUARDIAN_RUN,
    SVC_GUARDIAN, SpawnRequest, SyscallId, errno,
};

use crate::{Result, Shm, port_call, service_lookup, syscall};

/// What Guardian answered.
pub struct Reply {
    /// One of `GUARDIAN_*`.
    pub code: u32,
    data: [u8; IPC_MAX_DATA],
    len: usize,
}

impl Reply {
    fn new(message: &IpcMessage) -> Self {
        Self {
            code: message.flags,
            data: message.data,
            len: message.payload().len(),
        }
    }

    /// The process number, milliseconds or error that belongs to the code.
    pub fn number(&self) -> u32 {
        let [a, b, c, d, ..] = self.data;
        u32::from_le_bytes([a, b, c, d])
    }

    /// The account whose password is asked for.
    pub fn account(&self) -> &str {
        core::str::from_utf8(&self.data[..self.len]).unwrap_or("")
    }
}

/// Asks Guardian to run a command. `info` has its arguments and variables as at
/// [`delta_abi::START_INFO`]; its program becomes a child of this one. Returns after the answer of
/// the user. `account` and `password` are empty, except after `GUARDIAN_ASK`.
pub fn run(info: &[u8], account: &str, password: &str) -> Result<Reply> {
    let port = service_lookup(SVC_GUARDIAN)?;
    let mut memory = Shm::new(info.len())?;
    memory.truncate(info.len());
    memory.copy_from_slice(info);
    memory.allow(port)?;
    let request = GuardianRequest {
        shm: memory.id() as u32,
        len: info.len() as u32,
        name: account,
        password,
    };
    ask(port, MSG_GUARDIAN_RUN, &request)
}

/// Whether `password` belongs to `account`, with the same limits for wrong ones everywhere. Only for
/// programs of the system.
pub fn confirm(account: &str, password: &str) -> Result<Reply> {
    let request = GuardianRequest {
        name: account,
        password,
        ..Default::default()
    };
    ask(
        service_lookup(SVC_GUARDIAN)?,
        MSG_GUARDIAN_CONFIRM,
        &request,
    )
}

fn ask(port: usize, tag: u64, request: &GuardianRequest) -> Result<Reply> {
    let data = request.write().ok_or(errno::EINVAL)?;
    port_call(port, &IpcMessage::from_bytes(tag, &data)).map(|reply| Reply::new(&reply))
}

/// Starts a program with the rights of the system as a child of process `parent`. Only for Guardian.
pub fn spawn_for(parent: usize, name: &str, elf: &[u8], info: &[u8]) -> Result<usize> {
    let request = SpawnRequest {
        name: name.as_ptr() as usize,
        name_len: name.len(),
        elf: elf.as_ptr() as usize,
        elf_len: elf.len(),
        info: info.as_ptr() as usize,
        info_len: info.len(),
    };
    let args = [&raw const request as usize, parent, 0, 0];
    // SAFETY: the kernel only reads the request and the slices it names.
    unsafe { syscall(SyscallId::SpawnFor, args) }
}
