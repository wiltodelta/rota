use std::ffi::c_char;
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;

use rota_core::{ControlServer, ControlServerHandle};

use crate::scheduler_ffi::RotaSchedulerHandle;
use crate::{cstr_to_str, write_out_error};

pub struct RotaControlServerHandle {
    handle: ControlServerHandle,
}

/// Serves the control socket (the `rota` command and MCP) straight from the scheduler on the
/// server's own threads, so no request waits on, or blocks, the app's main thread.
///
/// # Safety
/// `scheduler` must be an un-freed pointer returned by `rota_scheduler_create`, and `socket_path`
/// a valid NUL-terminated UTF-8 string. The server keeps the scheduler alive until it is freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rota_control_server_start(
    scheduler: *const RotaSchedulerHandle,
    socket_path: *const c_char,
    out_error: *mut *mut c_char,
) -> *mut RotaControlServerHandle {
    let (Some(sched), Some(sock_str)) = (unsafe { scheduler.as_ref() }, unsafe { cstr_to_str(socket_path) })
    else {
        unsafe { write_out_error(out_error, "Invalid control server arguments.") };
        return ptr::null_mut();
    };
    match ControlServer::for_scheduler(PathBuf::from(sock_str), Arc::clone(&sched.scheduler)) {
        Ok(handle) => Box::into_raw(Box::new(RotaControlServerHandle { handle })),
        Err(err) => {
            unsafe { write_out_error(out_error, err.message) };
            ptr::null_mut()
        }
    }
}

/// # Safety
/// `handle` must be null or an un-freed pointer returned by `rota_control_server_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rota_control_server_free(handle: *mut RotaControlServerHandle) {
    if !handle.is_null() {
        unsafe {
            let box_h = Box::from_raw(handle);
            box_h.handle.stop();
        }
    }
}
