//! The walls Yapfast builds around the helper on Windows, before its first
//! instruction runs.
//!
//! Windows has no Landlock: a process can't confine its own files
//! and sockets after it starts. What it has is tokens and jobs, which the
//! parent chooses at `CreateProcess`:
//!
//! * An **AppContainer** token. The helper runs as a SID of its own
//!   (`Yapfast.PluginHelper`, one profile per Windows user). Such a token
//!   reaches only objects whose ACL names its SID or `ALL APPLICATION
//!   PACKAGES`: the parent grants the store (read), the compile cache (read,
//!   write, delete), the helper's own folder (read, execute, so the image and
//!   any DLL beside it load), and nothing else. The user's profile, the
//!   Discord token on disk, the other data of Yapfast's: unreadable. The token
//!   is Low integrity, so the cache is also labelled Low to stay writable.
//!   Network needs a capability (`internetClient` and the like), and the helper
//!   is given none, which refuses every socket, loopback included.
//! * A **job object**, with `KILL_ON_JOB_CLOSE` (Yapfast's handle to it is the
//!   helper's lease: a Yapfast that crashes, or is killed, takes the helper
//!   with it), one active process (no child, however it is started),
//!   `DIE_ON_UNHANDLED_EXCEPTION` (no Windows Error Reporting dialog holding a
//!   dead helper open), every UI restriction (no clipboard, no windows of
//!   other processes, no display or system settings), and `JOB_MEMORY`, the
//!   commit limit: the plugin budget plus [`super::JOB_HEADROOM_BYTES`], moved
//!   when the budget changes. Past it an allocation fails and the helper
//!   aborts, which the parent's restart logic treats as any crash.
//!
//! The process is created suspended, put in the job, then resumed, so the job
//! holds it from its first instruction. The pipes are made here and handed over
//! in a `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, so the helper inherits exactly its
//! three standard handles and none of Yapfast's other inheritable ones.
//!
//! What the helper then does to itself (privileges, mitigation policies) is in
//! `yapfast-plugin-host`'s `sandbox/windows.rs`, and it reads the job and the
//! token back from the kernel for its `Ready`, so the report is what is on,
//! not what this file meant.
//!
//! The builders ([`command_line`], [`environment_block`], [`JobPlan`],
//! [`grants`]) are plain data and build everywhere, so their tests run wherever
//! the crate is tested; only the calls into Win32 are Windows's.

#![cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "the builders are only called on Windows; their tests run everywhere"
    )
)]

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::Confine;

/// `CREATE_NO_WINDOW`, from `WinBase.h`: a console program started by a
/// windowed one gets no console of its own.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `CREATE_BREAKAWAY_FROM_JOB`: the new process isn't put in the creator's job.
pub const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// The AppContainer profile's name: one per Windows user, shared by every
/// Yapfast on it (a preview and the real one grant their own folders to the
/// same SID). Letters, digits and dots only, under 64 characters, as the
/// profile API wants.
pub const CONTAINER_NAME: &str = "Yapfast.PluginHelper";

/// What the profile shows in the system's lists.
pub const CONTAINER_DISPLAY: &str = "Yapfast plugin helper";
pub const CONTAINER_DESCRIPTION: &str = "The process Yapfast runs plugins in";

/// A command line for `CreateProcessW`, quoted the way Windows' `CommandLineToArgvW`
/// (and Rust's own argument parser) reads it back: an argument with a space, a
/// tab, a quote or nothing in it is wrapped in quotes; a quote inside is `\"`;
/// backslashes before a quote, or at the end of a quoted argument, are doubled.
pub fn command_line(program: &Path, arguments: &[OsString]) -> String {
    let mut out = String::new();
    append_argument(&mut out, &program.as_os_str().to_string_lossy());
    for argument in arguments {
        out.push(' ');
        append_argument(&mut out, &argument.to_string_lossy());
    }
    out
}

fn append_argument(out: &mut String, argument: &str) {
    let needs_quotes = argument.is_empty()
        || argument
            .chars()
            .any(|character| matches!(character, ' ' | '\t' | '\n' | '"'));
    if !needs_quotes {
        out.push_str(argument);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                // Each backslash before a quote is doubled, then the quote
                // escaped.
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                backslashes = 0;
                out.push('"');
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                out.push(other);
            }
        }
    }
    // Backslashes before the closing quote would escape it.
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// An environment block for `CreateProcessW` with `CREATE_UNICODE_ENVIRONMENT`:
/// `KEY=VALUE` strings, each NUL-terminated, sorted as Windows sorts them
/// (case-insensitively, by UTF-16 unit), and a second NUL at the end. An
/// empty environment is the two NULs.
pub fn environment_block(pairs: &[(OsString, OsString)]) -> Vec<u16> {
    let mut entries: Vec<Vec<u16>> = pairs
        .iter()
        .map(|(key, value)| {
            let mut entry = wide_units(key);
            entry.push(u16::from(b'='));
            entry.extend(wide_units(value));
            entry
        })
        .collect();
    entries.sort_by(|a, b| {
        let fold = |units: &Vec<u16>| -> Vec<u16> {
            units
                .iter()
                .map(|unit| {
                    char::from_u32(u32::from(*unit))
                        .and_then(|c| c.to_uppercase().next())
                        .map_or(*unit, |c| c as u16)
                })
                .collect()
        };
        fold(a).cmp(&fold(b))
    });
    let mut block = Vec::new();
    for entry in entries {
        block.extend(entry);
        block.push(0);
    }
    block.push(0);
    if block.len() == 1 {
        // An empty block is still two NULs.
        block.push(0);
    }
    block
}

/// The UTF-16 units of `text`, lossily where it isn't UTF-8-clean (an `OsStr`
/// on Windows always is). No terminator.
fn wide_units(text: &OsStr) -> Vec<u16> {
    text.to_string_lossy().encode_utf16().collect()
}

/// `text` as a NUL-terminated UTF-16 string.
pub fn wide(text: &OsStr) -> Vec<u16> {
    let mut units = wide_units(text);
    units.push(0);
    units
}

/// The job's limits as plain numbers, for the test and for the structure
/// [`live::JobHandle`] fills in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPlan {
    /// `JOB_OBJECT_LIMIT_*` bits.
    pub limit_flags: u32,
    pub active_processes: u32,
    /// The commit limit for the whole job, in bytes.
    pub memory_bytes: u64,
    /// `JOB_OBJECT_UILIMIT_*` bits.
    pub ui_restrictions: u32,
}

/// `JOB_OBJECT_LIMIT_*`, from `<winnt.h>`.
pub const LIMIT_ACTIVE_PROCESS: u32 = 0x8;
pub const LIMIT_JOB_MEMORY: u32 = 0x200;
pub const LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x400;
pub const LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
/// `JOB_OBJECT_UILIMIT_ALL`.
pub const UILIMIT_ALL: u32 = 0x1ff;

impl JobPlan {
    /// The plan for a commit limit: everything the module's documentation
    /// lists, with that ceiling.
    pub fn new(memory_bytes: u64) -> Self {
        JobPlan {
            limit_flags: LIMIT_KILL_ON_JOB_CLOSE
                | LIMIT_DIE_ON_UNHANDLED_EXCEPTION
                | LIMIT_ACTIVE_PROCESS
                | LIMIT_JOB_MEMORY,
            active_processes: 1,
            memory_bytes,
            ui_restrictions: UILIMIT_ALL,
        }
    }
}

/// One folder the AppContainer SID is granted, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub path: PathBuf,
    pub access: Access,
    /// Whether the folder is also labelled Low, so a Low-integrity token may
    /// write under it.
    pub label_low: bool,
}

/// What a grant allows, as a name the test can read; [`live`] turns it into
/// the access mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    ReadExecute,
    ReadWrite,
}

/// The folders the helper's SID needs: its own folder to load from, the store
/// to read, the cache to write. Nothing else in the data directory, so the
/// grants' settings, the token and the rest of Yapfast's files stay out of
/// reach.
pub fn grants(program: &Path, confine: &Confine) -> Vec<Grant> {
    let mut grants = Vec::new();
    if let Some(folder) = program.parent() {
        grants.push(Grant {
            path: folder.to_path_buf(),
            access: Access::ReadExecute,
            label_low: false,
        });
    }
    grants.push(Grant {
        path: confine.store.clone(),
        access: Access::Read,
        label_low: false,
    });
    grants.push(Grant {
        path: confine.cache.clone(),
        access: Access::ReadWrite,
        label_low: true,
    });
    grants
}

/// The mandatory label that marks a folder Low: the same string the helper
/// writes when it runs on its own (`sandbox/windows.rs`).
pub const LOW_LABEL_SDDL: &str = "S:(ML;OICI;NW;;;LW)";

/// `PROCESS_CREATION_MITIGATION_POLICY_*`, from `<winbase.h>` (macros, so not
/// in `windows-sys`): the mitigations set at creation, on from the first
/// instruction. DEP and SEHOP; the heap aborts on corruption; bottom-up and
/// high-entropy ASLR; strict handle checks (a bad handle is an exception, not
/// a silent success); no extension points (AppInit DLLs, IMEs, Winsock
/// providers); images from the system only (no remote, no Low-labelled,
/// System32 first); no fonts. Not here: win32k lockdown and Microsoft-signed
/// images only, which the helper sets on itself once its own startup is past
/// (`sandbox/windows.rs`), and dynamic code, which wasmtime's JIT needs.
pub const CREATION_MITIGATIONS: u64 = DEP_ENABLE
    | SEHOP_ENABLE
    | HEAP_TERMINATE_ALWAYS_ON
    | BOTTOM_UP_ASLR_ALWAYS_ON
    | HIGH_ENTROPY_ASLR_ALWAYS_ON
    | STRICT_HANDLE_CHECKS_ALWAYS_ON
    | EXTENSION_POINT_DISABLE_ALWAYS_ON
    | FONT_DISABLE_ALWAYS_ON
    | IMAGE_LOAD_NO_REMOTE_ALWAYS_ON
    | IMAGE_LOAD_NO_LOW_LABEL_ALWAYS_ON
    | IMAGE_LOAD_PREFER_SYSTEM32_ALWAYS_ON;

pub const DEP_ENABLE: u64 = 0x01;
pub const SEHOP_ENABLE: u64 = 0x04;
pub const HEAP_TERMINATE_ALWAYS_ON: u64 = 1 << 12;
pub const BOTTOM_UP_ASLR_ALWAYS_ON: u64 = 1 << 16;
pub const HIGH_ENTROPY_ASLR_ALWAYS_ON: u64 = 1 << 20;
pub const STRICT_HANDLE_CHECKS_ALWAYS_ON: u64 = 1 << 24;
pub const WIN32K_SYSTEM_CALL_DISABLE_ALWAYS_ON: u64 = 1 << 28;
pub const EXTENSION_POINT_DISABLE_ALWAYS_ON: u64 = 1 << 32;
pub const PROHIBIT_DYNAMIC_CODE_ALWAYS_ON: u64 = 1 << 36;
pub const BLOCK_NON_MICROSOFT_BINARIES_ALWAYS_ON: u64 = 1 << 44;
pub const FONT_DISABLE_ALWAYS_ON: u64 = 1 << 48;
pub const IMAGE_LOAD_NO_REMOTE_ALWAYS_ON: u64 = 1 << 52;
pub const IMAGE_LOAD_NO_LOW_LABEL_ALWAYS_ON: u64 = 1 << 56;
pub const IMAGE_LOAD_PREFER_SYSTEM32_ALWAYS_ON: u64 = 1 << 60;

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`: the process may not create
/// processes, however it asks. The job's process count says the same; two
/// walls for the one thing an escaped guest wants most.
pub const CHILD_PROCESS_RESTRICTED: u32 = 0x01;

#[cfg(windows)]
pub use live::{JobHandle, RawProcess, launch};

#[cfg(windows)]
mod live {
    use std::ffi::{OsStr, OsString};
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use std::path::Path;
    use std::process::ExitStatus;

    use anyhow::{Context, Result, anyhow};
    use windows_sys::Win32::Foundation::{
        DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GENERIC_WRITE,
        HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
        GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SetEntriesInAclW,
        SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, FreeSid, GetSecurityDescriptorSacl,
        LABEL_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_UI_RESTRICTIONS,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::super::{Confine, Helper, Inner, Job, Process, Stderr};
    use super::{
        Access, CHILD_PROCESS_RESTRICTED, CONTAINER_DESCRIPTION, CONTAINER_DISPLAY, CONTAINER_NAME,
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CREATION_MITIGATIONS, Grant, JobPlan,
        LOW_LABEL_SDDL, command_line, environment_block, grants, wide,
    };

    fn last_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    /// Memory `LocalAlloc` gave, freed with it.
    struct Local(*mut core::ffi::c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: a block a Win32 call allocated for us with LocalAlloc.
                unsafe { LocalFree(self.0 as HLOCAL) };
            }
        }
    }

    /// The job object, as a handle whose closing ends every process in it.
    pub struct JobHandle(OwnedHandle);

    impl JobHandle {
        /// A job with [`JobPlan::new`]'s limits for `memory_bytes`.
        pub fn new(memory_bytes: u64) -> std::io::Result<Self> {
            // SAFETY: an anonymous job with default security.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(last_error());
            }
            // SAFETY: a handle the call above returned, owned from here.
            let job = JobHandle(unsafe { OwnedHandle::from_raw_handle(handle) });
            job.set_memory(memory_bytes)?;
            let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: super::UILIMIT_ALL,
            };
            // SAFETY: a complete structure of the size passed.
            let set = unsafe {
                SetInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectBasicUIRestrictions,
                    (&raw const ui).cast(),
                    std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
                )
            };
            if set == 0 {
                return Err(last_error());
            }
            Ok(job)
        }

        /// Sets the extended limits with `memory_bytes` as the commit limit.
        /// The flags go with it every time: the structure is set whole.
        pub fn set_memory(&self, memory_bytes: u64) -> std::io::Result<()> {
            let plan = JobPlan::new(memory_bytes);
            // SAFETY: a zeroed plain-data structure, filled below.
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = plan.limit_flags;
            limits.BasicLimitInformation.ActiveProcessLimit = plan.active_processes;
            limits.JobMemoryLimit = usize::try_from(plan.memory_bytes).unwrap_or(usize::MAX);
            // SAFETY: a complete structure of the size passed.
            let set = unsafe {
                SetInformationJobObject(
                    self.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if set == 0 {
                return Err(last_error());
            }
            Ok(())
        }

        /// Puts `process` in the job. `process` is a live process handle the
        /// caller owns; it is only passed on to the kernel, never read.
        pub(in crate::spawn) fn assign(&self, process: RawHandle) -> std::io::Result<()> {
            // SAFETY: two live handles.
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } == 0 {
                return Err(last_error());
            }
            Ok(())
        }
    }

    /// A process started by `CreateProcessW` here: its handle and id.
    pub struct RawProcess {
        handle: OwnedHandle,
        id: u32,
    }

    impl RawProcess {
        pub fn id(&self) -> u32 {
            self.id
        }

        fn exit_status(&self) -> std::io::Result<ExitStatus> {
            use std::os::windows::process::ExitStatusExt;
            let mut code = 0;
            // SAFETY: a live process handle and a DWORD the call writes.
            if unsafe { GetExitCodeProcess(self.handle.as_raw_handle(), &raw mut code) } == 0 {
                return Err(last_error());
            }
            Ok(ExitStatus::from_raw(code))
        }

        pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
            // SAFETY: a live process handle; a zero wait only asks.
            match unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) } {
                WAIT_OBJECT_0 => self.exit_status().map(Some),
                WAIT_TIMEOUT => Ok(None),
                _ => Err(last_error()),
            }
        }

        pub fn kill(&mut self) -> std::io::Result<()> {
            // SAFETY: a live process handle.
            if unsafe { TerminateProcess(self.handle.as_raw_handle(), 1) } == 0 {
                let error = last_error();
                // Already gone is what a kill wants.
                if self.try_wait()?.is_some() {
                    return Ok(());
                }
                return Err(error);
            }
            Ok(())
        }

        pub fn wait(&mut self) -> std::io::Result<ExitStatus> {
            // SAFETY: a live process handle.
            if unsafe { WaitForSingleObject(self.handle.as_raw_handle(), INFINITE) }
                != WAIT_OBJECT_0
            {
                return Err(last_error());
            }
            self.exit_status()
        }
    }

    /// The AppContainer's SID, made or found.
    struct Container(PSID);

    impl Drop for Container {
        fn drop(&mut self) {
            // SAFETY: a SID the profile API allocated for us.
            unsafe { FreeSid(self.0) };
        }
    }

    impl Container {
        fn open() -> Result<Self> {
            let name = wide(OsStr::new(CONTAINER_NAME));
            let display = wide(OsStr::new(CONTAINER_DISPLAY));
            let description = wide(OsStr::new(CONTAINER_DESCRIPTION));
            let mut sid: PSID = std::ptr::null_mut();
            // SAFETY: NUL-terminated strings, no capabilities, and a SID the
            // call allocates on success.
            let made = unsafe {
                CreateAppContainerProfile(
                    name.as_ptr(),
                    display.as_ptr(),
                    description.as_ptr(),
                    std::ptr::null(),
                    0,
                    &raw mut sid,
                )
            };
            if made >= 0 && !sid.is_null() {
                return Ok(Container(sid));
            }
            // HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS): the profile is this
            // user's from an earlier run.
            let already = 0x8007_0000u32 | ERROR_ALREADY_EXISTS;
            if made as u32 != already {
                return Err(anyhow!(
                    "the AppContainer profile could not be made (HRESULT {made:#010x})"
                ));
            }
            // SAFETY: as above.
            let derived =
                unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &raw mut sid) };
            if derived < 0 || sid.is_null() {
                return Err(anyhow!(
                    "the AppContainer profile exists but its SID could not be read (HRESULT {derived:#010x})"
                ));
            }
            Ok(Container(sid))
        }

        /// Adds an ACE for the SID to `grant.path`'s DACL, and labels the folder
        /// Low where the grant says so.
        fn grant(&self, grant: &Grant) -> Result<()> {
            let path = wide(grant.path.as_os_str());
            let access = match grant.access {
                Access::Read => FILE_GENERIC_READ,
                Access::ReadExecute => FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
                Access::ReadWrite => FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
            };
            let mut old_dacl: *mut ACL = std::ptr::null_mut();
            let mut descriptor = std::ptr::null_mut();
            // SAFETY: a NUL-terminated path; the out-parameters point into a
            // descriptor the call allocates, freed by `Local`.
            let read = unsafe {
                GetNamedSecurityInfoW(
                    path.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &raw mut old_dacl,
                    std::ptr::null_mut(),
                    &raw mut descriptor,
                )
            };
            let _descriptor = Local(descriptor);
            if read != ERROR_SUCCESS {
                return Err(anyhow!(
                    "the ACL of `{}` could not be read (error {read})",
                    grant.path.display()
                ));
            }
            let entry = EXPLICIT_ACCESS_W {
                grfAccessPermissions: access,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: self.0.cast(),
                },
            };
            let mut new_dacl: *mut ACL = std::ptr::null_mut();
            // SAFETY: one complete entry, the old ACL from the live descriptor,
            // and a new ACL the call allocates, freed by `Local`.
            let merged =
                unsafe { SetEntriesInAclW(1, &raw const entry, old_dacl, &raw mut new_dacl) };
            let new_dacl_owned = Local(new_dacl.cast());
            if merged != ERROR_SUCCESS {
                return Err(anyhow!(
                    "the ACL of `{}` could not be extended (error {merged})",
                    grant.path.display()
                ));
            }
            // SAFETY: a NUL-terminated path and a complete ACL.
            let written = unsafe {
                SetNamedSecurityInfoW(
                    path.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    new_dacl_owned.0.cast::<ACL>().cast_const(),
                    std::ptr::null(),
                )
            };
            if written != ERROR_SUCCESS {
                return Err(anyhow!(
                    "the ACL of `{}` could not be written (error {written})",
                    grant.path.display()
                ));
            }
            if grant.label_low {
                label_low(&grant.path)?;
            }
            Ok(())
        }
    }

    /// Labels `path` Low, so a Low-integrity token may write under it.
    fn label_low(path: &Path) -> Result<()> {
        let sddl = wide(OsStr::new(LOW_LABEL_SDDL));
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated SDDL string; the descriptor is allocated
        // on success and freed by `Local`.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &raw mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(anyhow!(
                "the Low label could not be made ({})",
                last_error()
            ));
        }
        let descriptor = Local(descriptor);
        let mut present = 0;
        let mut defaulted = 0;
        let mut sacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: a descriptor the call above made; the out-parameters are
        // written by the call.
        if unsafe {
            GetSecurityDescriptorSacl(
                descriptor.0,
                &raw mut present,
                &raw mut sacl,
                &raw mut defaulted,
            )
        } == 0
            || present == 0
        {
            return Err(anyhow!("the Low label has no SACL ({})", last_error()));
        }
        let name = wide(path.as_os_str());
        // SAFETY: a NUL-terminated path and a SACL inside a live descriptor.
        let error = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
                sacl,
            )
        };
        if error != ERROR_SUCCESS {
            return Err(anyhow!(
                "`{}` could not be labelled Low (error {error})",
                path.display()
            ));
        }
        Ok(())
    }

    /// An inheritable pipe pair, the parent's end made non-inheritable.
    fn pipe() -> std::io::Result<(OwnedHandle, OwnedHandle)> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 1,
        };
        let mut read: HANDLE = std::ptr::null_mut();
        let mut write: HANDLE = std::ptr::null_mut();
        // SAFETY: two handles the call writes; default buffer size.
        if unsafe { CreatePipe(&raw mut read, &raw mut write, &raw const attributes, 0) } == 0 {
            return Err(last_error());
        }
        // SAFETY: handles the call above returned, owned from here.
        Ok(unsafe {
            (
                OwnedHandle::from_raw_handle(read),
                OwnedHandle::from_raw_handle(write),
            )
        })
    }

    fn not_inheritable(handle: &OwnedHandle) -> std::io::Result<()> {
        // SAFETY: a live handle; clearing one flag.
        if unsafe { SetHandleInformation(handle.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// An inheritable duplicate of `handle`.
    fn inheritable_copy(handle: RawHandle) -> std::io::Result<OwnedHandle> {
        let mut copy: HANDLE = std::ptr::null_mut();
        // SAFETY: a live source handle in this process; the copy is written
        // on success.
        let made = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                handle,
                GetCurrentProcess(),
                &raw mut copy,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if made == 0 {
            return Err(last_error());
        }
        // SAFETY: a handle the call returned, owned from here.
        Ok(unsafe { OwnedHandle::from_raw_handle(copy) })
    }

    /// The `NUL` device, inheritable, for writing.
    fn null_device() -> std::io::Result<OwnedHandle> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 1,
        };
        let name = wide(OsStr::new("NUL"));
        // SAFETY: a NUL-terminated device name and complete attributes.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &raw const attributes,
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        // SAFETY: a handle the call returned, owned from here.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    /// The helper's standard error as an inheritable handle.
    fn stderr_handle(stderr: &Stderr) -> std::io::Result<OwnedHandle> {
        match stderr {
            Stderr::Null => null_device(),
            Stderr::File(file) => inheritable_copy(file.as_raw_handle()),
            Stderr::Inherit => {
                // SAFETY: a query for the process's own standard handle.
                let own = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
                if own.is_null() || own == INVALID_HANDLE_VALUE {
                    // A windowed Yapfast started from Explorer has none.
                    return null_device();
                }
                inheritable_copy(own)
            }
        }
    }

    /// A `PROC_THREAD_ATTRIBUTE_LIST` with room for `count` attributes, in
    /// memory aligned for anything the kernel puts there.
    struct Attributes {
        storage: Vec<u64>,
    }

    impl Attributes {
        fn new(count: u32) -> std::io::Result<Self> {
            let mut size = 0usize;
            // SAFETY: a size query, as the API documents: a null list and a
            // size the call writes; it fails with ERROR_INSUFFICIENT_BUFFER
            // by design.
            unsafe {
                InitializeProcThreadAttributeList(std::ptr::null_mut(), count, 0, &raw mut size);
            }
            if size == 0 {
                return Err(last_error());
            }
            let mut storage = vec![0u64; size.div_ceil(8)];
            // SAFETY: a buffer of the size the first call asked for.
            if unsafe {
                InitializeProcThreadAttributeList(
                    storage.as_mut_ptr().cast(),
                    count,
                    0,
                    &raw mut size,
                )
            } == 0
            {
                return Err(last_error());
            }
            Ok(Attributes { storage })
        }

        fn list(&mut self) -> *mut core::ffi::c_void {
            self.storage.as_mut_ptr().cast()
        }

        /// Adds one attribute; `value` must outlive the `CreateProcessW` call.
        fn set(
            &mut self,
            attribute: u32,
            value: *const core::ffi::c_void,
            size: usize,
        ) -> std::io::Result<()> {
            // SAFETY: an initialized list and a value the caller keeps alive.
            if unsafe {
                UpdateProcThreadAttribute(
                    self.list(),
                    0,
                    attribute as usize,
                    value,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            } == 0
            {
                return Err(last_error());
            }
            Ok(())
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: a list the constructor initialized.
            unsafe { DeleteProcThreadAttributeList(self.list()) };
        }
    }

    /// Starts `program` inside the AppContainer and the job, with exactly the
    /// three standard handles, suspended until the job holds it. `stderr` is
    /// only borrowed (its handle is duplicated), so a caller whose launch fails
    /// still has it for the ordinary start.
    pub fn launch(
        program: &Path,
        arguments: &[OsString],
        environment: &[(OsString, OsString)],
        stderr: &Stderr,
        confine: &Confine,
    ) -> Result<Helper> {
        // The strongest start first, then the same with one thing taken off at
        // a time that some Windows refuses: the creation-time mitigation
        // policies (the helper sets what it can on itself afterwards), and
        // breaking away from the job Yapfast was started in. A container with
        // less is far better than none, and every reason is kept for the
        // sandbox check.
        let mut reasons = Vec::new();
        for (policy, breakaway) in [(true, true), (false, true), (true, false), (false, false)] {
            match launch_once(
                program,
                arguments,
                environment,
                stderr,
                confine,
                policy,
                breakaway,
            ) {
                Ok(helper) => {
                    if !reasons.is_empty() {
                        tracing::warn!(
                            reasons = %reasons.join("; "),
                            policy,
                            breakaway,
                            "the plugin helper started in its AppContainer after an earlier attempt failed"
                        );
                    }
                    return Ok(helper);
                }
                Err(error) => reasons.push(format!(
                    "{} policies, {}: {error:#}",
                    if policy { "with" } else { "without" },
                    if breakaway {
                        "breaking away"
                    } else {
                        "inside the job"
                    },
                )),
            }
        }
        Err(anyhow!("{}", reasons.join("; ")))
    }

    fn launch_once(
        program: &Path,
        arguments: &[OsString],
        environment: &[(OsString, OsString)],
        stderr: &Stderr,
        confine: &Confine,
        policy: bool,
        breakaway: bool,
    ) -> Result<Helper> {
        let container = Container::open()?;
        for grant in grants(program, confine) {
            if let Err(error) = container.grant(&grant) {
                // The helper's own folder may be Program Files, whose ACL the
                // person can't change and which ALL APPLICATION PACKAGES
                // already reads; if it doesn't, CreateProcess says so below.
                // The store and the cache are the person's own.
                if grant.access == Access::ReadExecute {
                    tracing::debug!(%error, "the helper's folder keeps its ACL");
                } else {
                    return Err(error);
                }
            }
        }
        let job = JobHandle::new(super::super::job_memory_limit(confine.memory_bytes))
            .context("the plugin helper's job object could not be made")?;
        // The child reads the first pipe and writes the second.
        let (child_stdin, parent_stdin) = pipe().context("the helper's input pipe")?;
        let (parent_stdout, child_stdout) = pipe().context("the helper's output pipe")?;
        not_inheritable(&parent_stdin).context("the helper's input pipe")?;
        not_inheritable(&parent_stdout).context("the helper's output pipe")?;
        let child_stderr = stderr_handle(stderr).context("the helper's standard error")?;
        let handles: [HANDLE; 3] = [
            child_stdin.as_raw_handle(),
            child_stdout.as_raw_handle(),
            child_stderr.as_raw_handle(),
        ];
        let capabilities = SECURITY_CAPABILITIES {
            AppContainerSid: container.0,
            Capabilities: std::ptr::null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let mitigations: u64 = CREATION_MITIGATIONS;
        let child_policy: u32 = CHILD_PROCESS_RESTRICTED;
        let mut attributes = Attributes::new(if policy { 4 } else { 2 })
            .context("the helper's process attributes")?;
        attributes
            .set(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                (&raw const capabilities).cast(),
                std::mem::size_of::<SECURITY_CAPABILITIES>(),
            )
            .context("the helper's AppContainer attribute")?;
        attributes
            .set(
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_ptr().cast(),
                std::mem::size_of_val(&handles),
            )
            .context("the helper's handle list")?;
        if policy {
            attributes
                .set(
                    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
                    (&raw const mitigations).cast(),
                    std::mem::size_of::<u64>(),
                )
                .context("the helper's mitigation policy")?;
            attributes
                .set(
                    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                    (&raw const child_policy).cast(),
                    std::mem::size_of::<u32>(),
                )
                .context("the helper's child process policy")?;
        }
        // SAFETY: a zeroed plain-data structure, filled below.
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        startup.StartupInfo.hStdError = handles[2];
        startup.lpAttributeList = attributes.list();
        let program_w = wide(program.as_os_str());
        let mut command = wide(OsStr::new(&command_line(program, arguments)));
        let block = environment_block(environment);
        let cwd = wide(confine.cache.as_os_str());
        // SAFETY: a zeroed plain-data structure the call fills.
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer names a NUL-terminated buffer or a complete
        // structure that lives across the call; the attribute list's values
        // (`capabilities`, `handles`, `mitigations`, `child_policy`) live in
        // this frame too.
        let created = unsafe {
            CreateProcessW(
                program_w.as_ptr(),
                command.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                CREATE_NO_WINDOW
                    | if breakaway {
                        CREATE_BREAKAWAY_FROM_JOB
                    } else {
                        0
                    }
                    | CREATE_SUSPENDED
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                block.as_ptr().cast(),
                cwd.as_ptr(),
                &raw const startup.StartupInfo,
                &raw mut info,
            )
        };
        if created == 0 {
            return Err(anyhow!(
                "could not start {} in an AppContainer: {}",
                program.display(),
                last_error()
            ));
        }
        // SAFETY: handles the call returned, owned from here.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(info.hProcess),
                OwnedHandle::from_raw_handle(info.hThread),
            )
        };
        // The child has its copies; the parent's are closed so the pipes
        // report the child's end closing.
        drop(child_stdin);
        drop(child_stdout);
        drop(child_stderr);
        // A helper that can't be put in the job still runs, in its container:
        // without the job it has no memory ceiling and doesn't end with
        // Yapfast by itself (it ends when its pipe does), which the sandbox
        // check says.
        let job = match job.assign(process.as_raw_handle()) {
            Ok(()) => Job(Some(job)),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "the plugin helper could not be put in its job object; it runs in its AppContainer without one"
                );
                Job(None)
            }
        };
        // SAFETY: the main thread's handle, suspended by CREATE_SUSPENDED.
        if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
            let error = last_error();
            // SAFETY: as above.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            return Err(anyhow!("the helper could not be resumed: {error}"));
        }
        drop(thread);
        Ok(Helper {
            child: Process(Inner::Raw(RawProcess {
                handle: process,
                id: info.dwProcessId,
            })),
            stdin: File::from(parent_stdin),
            stdout: File::from(parent_stdout),
            job,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_command_line_quotes_what_windows_would_split() {
        assert_eq!(
            command_line(
                Path::new(r"C:\Yapfast\yapfast-plugins.exe"),
                &args(&["run"])
            ),
            r"C:\Yapfast\yapfast-plugins.exe run"
        );
        assert_eq!(
            command_line(
                Path::new(r"C:\Program Files\Yapfast\yapfast-plugins.exe"),
                &args(&["--cache", r"C:\Users\a b\plugins\cache\"])
            ),
            r#""C:\Program Files\Yapfast\yapfast-plugins.exe" --cache "C:\Users\a b\plugins\cache\\""#,
            "a trailing backslash inside quotes is doubled"
        );
        assert_eq!(
            command_line(Path::new("x"), &args(&["", r#"say "hi" \"there""#])),
            r#"x "" "say \"hi\" \\\"there\"""#
        );
        assert_eq!(
            command_line(Path::new("x"), &args(&["tab\there"])),
            "x \"tab\there\""
        );
    }

    #[test]
    fn the_environment_block_is_sorted_and_double_terminated() {
        let block = environment_block(&[
            (OsString::from("b"), OsString::from("2")),
            (OsString::from("A"), OsString::from("1")),
            (OsString::from("SystemRoot"), OsString::from(r"C:\Windows")),
        ]);
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "A=1\0b=2\0SystemRoot=C:\\Windows\0\0");
        assert_eq!(environment_block(&[]), vec![0, 0], "empty is two NULs");
    }

    #[test]
    fn the_job_plan_ends_with_yapfast_and_holds_one_process() {
        let plan = JobPlan::new(2048 << 20);
        assert_ne!(plan.limit_flags & LIMIT_KILL_ON_JOB_CLOSE, 0);
        assert_ne!(plan.limit_flags & LIMIT_ACTIVE_PROCESS, 0);
        assert_ne!(plan.limit_flags & LIMIT_JOB_MEMORY, 0);
        assert_ne!(plan.limit_flags & LIMIT_DIE_ON_UNHANDLED_EXCEPTION, 0);
        assert_eq!(plan.active_processes, 1);
        assert_eq!(plan.memory_bytes, 2048 << 20);
        assert_eq!(plan.ui_restrictions, UILIMIT_ALL);
        // Nothing that caps time: a plugin may run all day.
        assert_eq!(plan.limit_flags & 0x2, 0, "no per-process time limit");
        assert_eq!(plan.limit_flags & 0x4, 0, "no per-job time limit");
    }

    #[test]
    fn the_grants_are_the_helper_folder_the_store_and_the_cache_only() {
        // Built with `join`, so the test reads the same on a Linux runner,
        // where a backslash is not a separator.
        let data = PathBuf::from("Users").join("a").join("yapfast");
        let confine = Confine {
            store: data.join("plugins").join("store"),
            cache: data.join("plugins").join("cache"),
            memory_bytes: 1,
        };
        let install = PathBuf::from("Program Files").join("Yapfast");
        let list = grants(&install.join("yapfast-plugins.exe"), &confine);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].path, install);
        assert_eq!(list[0].access, Access::ReadExecute);
        assert_eq!(list[1].path, confine.store);
        assert_eq!(list[1].access, Access::Read);
        assert!(!list[1].label_low, "the store stays Medium: only read");
        assert_eq!(list[2].path, confine.cache);
        assert_eq!(list[2].access, Access::ReadWrite);
        assert!(
            list[2].label_low,
            "the cache is labelled Low so Low may write it"
        );
        // The data directory itself is never granted.
        assert!(list.iter().all(|grant| grant.path != data));
    }

    #[test]
    fn the_creation_mitigations_leave_the_jit_and_startup_alone() {
        let on = CREATION_MITIGATIONS;
        for bit in [
            DEP_ENABLE,
            SEHOP_ENABLE,
            HEAP_TERMINATE_ALWAYS_ON,
            BOTTOM_UP_ASLR_ALWAYS_ON,
            HIGH_ENTROPY_ASLR_ALWAYS_ON,
            STRICT_HANDLE_CHECKS_ALWAYS_ON,
            EXTENSION_POINT_DISABLE_ALWAYS_ON,
            FONT_DISABLE_ALWAYS_ON,
            IMAGE_LOAD_NO_REMOTE_ALWAYS_ON,
            IMAGE_LOAD_NO_LOW_LABEL_ALWAYS_ON,
            IMAGE_LOAD_PREFER_SYSTEM32_ALWAYS_ON,
        ] {
            assert_ne!(on & bit, 0, "{bit:#x}");
        }
        assert_eq!(
            on & PROHIBIT_DYNAMIC_CODE_ALWAYS_ON,
            0,
            "Cranelift writes code"
        );
        assert_eq!(
            on & WIN32K_SYSTEM_CALL_DISABLE_ALWAYS_ON,
            0,
            "set after startup instead"
        );
        assert_eq!(
            on & BLOCK_NON_MICROSOFT_BINARIES_ALWAYS_ON,
            0,
            "the helper isn't Microsoft's"
        );
        // The winbase.h positions: each ALWAYS_ON bit sits at a multiple of four.
        assert_eq!(EXTENSION_POINT_DISABLE_ALWAYS_ON, 0x1_0000_0000);
        assert_eq!(IMAGE_LOAD_PREFER_SYSTEM32_ALWAYS_ON, 0x1000_0000_0000_0000);
        assert_eq!(CHILD_PROCESS_RESTRICTED, 1);
    }

    #[test]
    fn the_container_name_is_one_the_profile_api_takes() {
        assert!(CONTAINER_NAME.len() < 64);
        assert!(
            CONTAINER_NAME
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.')
        );
    }
}
