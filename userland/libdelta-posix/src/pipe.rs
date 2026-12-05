//! Client of the pipe server (`svc.pipe`).

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_PIPE_CLOSE, MSG_PIPE_CREATE, MSG_PIPE_READ, MSG_PIPE_SHARE,
    MSG_PIPE_WRITE, SVC_PIPE, errno,
};
use libdelta::{Result, port_call, service_lookup};

fn call(tag: u64, id: u32, data: &[u8]) -> Result<IpcMessage> {
    let mut request = IpcMessage::new(tag);
    request.flags = id;
    request.data[..data.len()].copy_from_slice(data);
    request.len = data.len() as u32;
    let reply = port_call(service_lookup(SVC_PIPE)?, &request)?;
    match reply.flags as i32 as isize {
        status if status < 0 => Err(status),
        _ => Ok(reply),
    }
}

pub fn create() -> Result<u32> {
    call(MSG_PIPE_CREATE, 0, &[]).map(|reply| reply.flags)
}

pub fn share(id: u32, write: bool) {
    let _ = call(MSG_PIPE_SHARE, id, &[u8::from(write)]);
}

pub fn close(id: u32, write: bool) {
    let _ = call(MSG_PIPE_CLOSE, id, &[u8::from(write)]);
}

pub fn write(id: u32, data: &[u8]) -> Result<usize> {
    for part in data.chunks(IPC_MAX_DATA) {
        call(MSG_PIPE_WRITE, id, part)?;
    }
    Ok(data.len())
}

/// Some bytes, at most [`IPC_MAX_DATA`]. None at the end.
pub fn read(id: u32, out: &mut [u8]) -> Result<usize> {
    if out.is_empty() {
        return Err(errno::EINVAL);
    }
    let most = out.len().min(IPC_MAX_DATA) as u8;
    let reply = call(MSG_PIPE_READ, id, &[most])?;
    let len = (reply.len as usize).min(out.len());
    out[..len].copy_from_slice(&reply.data[..len]);
    Ok(len)
}
