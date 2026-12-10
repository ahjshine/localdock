//! Thin Win32 helpers: job objects (track + kill a whole process tree), Ctrl+Break for graceful stop.
#![cfg(windows)]
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_BREAK_EVENT};
use windows_sys::Win32::System::JobObjects::*;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// A job object owning one project's process tree. Children spawned by the root inherit the job,
/// so the whole tree can be enumerated and terminated without touching unrelated processes.
pub struct Job(HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new(kill_on_close: bool) -> std::io::Result<Job> {
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() { return Err(std::io::Error::last_os_error()); }
        let j = Job(h);
        j.set_kill_on_close(kill_on_close);
        Ok(j)
    }

    /// With kill-on-close the OS stops the tree even if LocalDock crashes, so nothing is orphaned.
    pub fn set_kill_on_close(&self, on: bool) {
        unsafe {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            if on { info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE; }
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
    }

    pub fn assign(&self, process: HANDLE) -> bool { unsafe { AssignProcessToJobObject(self.0, process) != 0 } }

    pub fn terminate(&self) { unsafe { TerminateJobObject(self.0, 1); } }

    pub fn active(&self) -> u32 {
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            let ok = QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            );
            if ok == 0 { 0 } else { info.ActiveProcesses }
        }
    }

}

impl Drop for Job {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}

static CONSOLE: Mutex<()> = Mutex::new(());

/// Sends Ctrl+Break to the process group rooted at `pid` (spawned with CREATE_NEW_PROCESS_GROUP).
/// Node, Python, Go, docker compose etc. treat it as an interrupt and shut down cleanly.
pub fn ctrl_break(pid: u32) -> bool {
    let _g = CONSOLE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 { return false; }
        // Ignore the event ourselves while attached to the child's console.
        SetConsoleCtrlHandler(None, 1);
        let ok = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0;
        FreeConsole();
        ok
    }
}

/// Force-kills an external process tree (only after explicit user confirmation).
pub fn kill_tree(pid: u32) -> Result<(), String> {
    let out = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}
