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
//!   PACKAGES`: the parent grants the store (read) and the helper's own folder
//!   (read, execute, so the image and any DLL beside it load) to ALL
//!   APPLICATION PACKAGES, the container's own compile cache (read, write,
//!   delete) to its package alone, and nothing else ([`Who`] says why). The user's profile, the
//!   Discord token on disk, the other data of Yapfast's: unreadable. The token
//!   is Low integrity, so the cache is also labelled Low to stay writable. The
//!   label is put on here, at Medium, before the helper exists
//!   (`prepare_low_folder`): a Low process can't label anything, and
//!   labelling an existing folder takes `WRITE_OWNER`, which a folder under
//!   `C:\` doesn't give its maker, so a cache that can't be labelled is made
//!   again with the label in its security descriptor, which needs no such
//!   right.
//!   Network needs a capability (`internetClient` and the like), and the helper
//!   is given none, which refuses every socket, loopback included.
//! * A **job object**, with `KILL_ON_JOB_CLOSE` (Yapfast's handle to it is the
//!   helper's lease: a Yapfast that crashes, or is killed, takes the helper
//!   with it), one active process (no child, however it is started),
//!   `DIE_ON_UNHANDLED_EXCEPTION` (no Windows Error Reporting dialog holding a
//!   dead helper open), the eight classic UI restrictions (no clipboard, no windows of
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
/// `DETACHED_PROCESS`: a console program started with no console at all. With
/// `CREATE_NO_WINDOW` Windows 10 still starts a hidden conhost.exe for it, a
/// child process; under `PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY` that
/// start is refused and the console's set-up fails the helper's DLL start-up
/// (0xC0000142) before its first instruction. Chromium starts its sandboxed
/// processes detached for the same reason. The pipes are unaffected.
pub const DETACHED_PROCESS: u32 = 0x0000_0008;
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
/// The eight classic `JOB_OBJECT_UILIMIT_*` bits (handles, both clipboards,
/// system parameters, display settings, global atoms, desktop, exit
/// Windows), which every Windows since XP takes. Chromium's lockdown job sets
/// exactly these, one by one. Not the SDK's `JOB_OBJECT_UILIMIT_ALL`: newer
/// SDKs put `IME` (0x100) and `INJECTION` (0x200) in it, and Windows 10
/// refuses a job's UI restrictions with either (error 87, "The parameter is
/// incorrect"), which took the whole job, and with it every AppContainer
/// start, down.
pub const UILIMIT_ALL: u32 = 0xff;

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

/// One folder the AppContainer is granted, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub path: PathBuf,
    pub access: Access,
    /// Whose ACE it is.
    pub who: Who,
    /// Whether the folder's DACL is replaced by Yapfast's own, protected from
    /// what the folders above it hold ([`own_dacl_sddl`]): the person,
    /// SYSTEM and Administrators, and this grant. Otherwise the grant is added
    /// to what the folder has.
    pub own: bool,
    /// Whether the folder is also labelled Low, so a Low-integrity token may
    /// write under it.
    pub label_low: bool,
}

/// Whose ACE a grant is.
///
/// A Windows 10 PC showed (sandbox-diag's isolate lines, job 6) that any ACE
/// for one *specific* package SID in a file's DACL makes the file unreadable
/// to a plain Low-integrity token, even where the person's and Users' ACEs
/// grant read, while an ACE for ALL APPLICATION PACKAGES does not. So what a
/// Low helper outside the container must also read (the store, the helper's
/// folder) is granted to ALL APPLICATION PACKAGES, as Program Files is, and
/// only the container's own cache, which nothing else uses and which must not
/// be writable by every AppContainer app (it holds compiled code the helper
/// runs), names the helper's package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// `S-1-15-2-1`, ALL APPLICATION PACKAGES.
    AllPackages,
    /// The `Yapfast.PluginHelper` profile's SID.
    Package,
}

/// The SID string of ALL APPLICATION PACKAGES.
pub const ALL_PACKAGES_SID: &str = "S-1-15-2-1";

/// What a grant allows, as a name the test can read; [`live`] turns it into
/// the access mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    ReadExecute,
    ReadWrite,
    /// Passing through a folder to what is inside it, nothing else: no
    /// listing, no reading, no writing.
    Traverse,
}

impl Access {
    /// The access mask: `FILE_GENERIC_READ`, plus `FILE_GENERIC_EXECUTE`, or
    /// plus `FILE_GENERIC_WRITE` and `DELETE`.
    pub fn mask(self) -> u32 {
        const READ: u32 = 0x0012_0089;
        const EXECUTE: u32 = 0x0012_00a0;
        const WRITE: u32 = 0x0012_0116;
        const DELETE: u32 = 0x0001_0000;
        /// FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE.
        const TRAVERSE: u32 = 0x0010_00a0;
        match self {
            Access::Read => READ,
            Access::ReadExecute => READ | EXECUTE,
            Access::ReadWrite => READ | WRITE | DELETE,
            Access::Traverse => TRAVERSE,
        }
    }
}

/// The folders the AppContainer needs: its own folder to load from, the store
/// to read, the cache to write. Nothing else in the data directory, so the
/// grants' settings, the token and the rest of Yapfast's files stay out of
/// reach. `confine.cache` is the container's own cache ([`container_cache`]).
pub fn grants(program: &Path, confine: &Confine) -> Vec<Grant> {
    let mut grants = Vec::new();
    if let Some(folder) = program.parent() {
        grants.push(Grant {
            path: folder.to_path_buf(),
            access: Access::ReadExecute,
            who: Who::AllPackages,
            own: false,
            label_low: false,
        });
    }
    // The folders above the container's cache and the store, passed
    // through only: an AppContainer token may have no "bypass traverse
    // checking", and then each folder on the path must let it through.
    // ALL APPLICATION PACKAGES, this folder only: one package's ACE here
    // would keep the Low helper out of the cache root again.
    let mut above: Vec<PathBuf> = Vec::new();
    for folder in [confine.store.parent(), confine.cache.parent()]
        .into_iter()
        .flatten()
    {
        if !above.iter().any(|known| known == folder) {
            above.push(folder.to_path_buf());
        }
    }
    for folder in above {
        grants.push(Grant {
            path: folder,
            access: Access::Traverse,
            who: Who::AllPackages,
            own: false,
            label_low: false,
        });
    }
    grants.push(Grant {
        path: confine.store.clone(),
        access: Access::Read,
        who: Who::AllPackages,
        own: true,
        label_low: false,
    });
    grants.push(Grant {
        path: confine.cache.clone(),
        access: Access::ReadWrite,
        who: Who::Package,
        own: true,
        label_low: true,
    });
    grants
}

/// The cache an AppContainer start uses: a folder of its own inside the
/// cache, so its package ACE never sits on the cache a helper outside the
/// container uses.
pub fn container_cache(cache: &Path) -> PathBuf {
    cache.join("appcontainer")
}

/// Yapfast's own DACL for a folder, protected (`P`: nothing inherited from
/// the folders above, whose ACEs this PC can't vouch for: another app's
/// package SID there denies a Low token), inherited by what it holds: the
/// person (`user`, a SID string), SYSTEM and Administrators with full
/// control, and each of `extras` (a SID string, an access mask, and whether
/// what the folder holds inherits it).
pub fn own_dacl_sddl(user: &str, extras: &[(&str, u32, bool)]) -> String {
    let mut sddl = format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    for (sid, mask, inherited) in extras {
        sddl.push_str(&ace_sddl(sid, *mask, *inherited));
    }
    sddl
}

/// One allow ACE as SDDL: inherited by folders and files (`OICI`), or for
/// this folder only.
pub fn ace_sddl(sid: &str, mask: u32, inherited: bool) -> String {
    let flags = if inherited { "OICI" } else { "" };
    format!("(A;{flags};{mask:#x};;;{sid})")
}

/// Whether a folder's DACL, as SDDL, is already the one [`own_dacl_sddl`]
/// asks for, both written out by Windows: protected, and the same ACEs in any
/// order. Windows may add `AI` to the flags; that changes nothing.
pub fn is_own_dacl(current: &str, wanted: &str) -> bool {
    fn parts(sddl: &str) -> Option<(String, Vec<String>)> {
        let dacl = &sddl[sddl.find("D:")? + 2..];
        let end = dacl.find("S:").unwrap_or(dacl.len());
        let dacl = &dacl[..end];
        let flags_end = dacl.find('(').unwrap_or(dacl.len());
        let mut aces: Vec<String> = dacl[flags_end..]
            .split(')')
            .filter(|ace| !ace.is_empty())
            .map(|ace| ace.trim_start_matches('(').to_owned())
            .collect();
        aces.sort();
        Some((dacl[..flags_end].to_owned(), aces))
    }
    match (parts(current), parts(wanted)) {
        (Some((flags, aces)), Some((_, wanted_aces))) => flags.contains('P') && aces == wanted_aces,
        _ => false,
    }
}

/// The mandatory label that marks a folder Low: the same string the helper
/// writes when it runs on its own (`sandbox/windows.rs`).
pub const LOW_LABEL_SDDL: &str = "S:(ML;OICI;NW;;;LW)";

/// Whether a folder's security, written out as SDDL, carries the Low label in
/// a form that does its job: a mandatory label ACE for the Low level (`LW`, or
/// its SID) that applies to the folder itself (not inherit-only) and is
/// inherited by the files and folders made in it (`OI` and `CI`), with no-write-up
/// as its policy. A label without the inheritance would let the helper write
/// the folder but not a file it then made there.
pub fn has_low_label(sddl: &str) -> bool {
    let Some(start) = sddl.find("S:") else {
        return false;
    };
    sddl[start..].split('(').skip(1).any(|ace| {
        let ace = ace.split(')').next().unwrap_or_default();
        let fields: Vec<&str> = ace.split(';').collect();
        let [kind, flags, rights, _, _, sid, ..] = fields.as_slice() else {
            return false;
        };
        // Flags and rights are runs of two-letter codes: `CIOI` holds `CI`
        // and `OI`, not `IO`.
        let codes = |field: &str| -> Vec<String> {
            field
                .as_bytes()
                .chunks(2)
                .map(|pair| String::from_utf8_lossy(pair).into_owned())
                .collect()
        };
        let flags = codes(flags);
        let rights = codes(rights);
        let has = |list: &[String], code: &str| list.iter().any(|item| item == code);
        *kind == "ML"
            && has(&flags, "OI")
            && has(&flags, "CI")
            && !has(&flags, "IO")
            && (rights.is_empty() || has(&rights, "NW"))
            && (*sid == "LW" || *sid == "S-1-16-4096")
    })
}

/// How the cache came to carry the Low label, for the sandbox check.
///
/// Setting a mandatory label on an existing object takes `WRITE_OWNER` on it,
/// which the owner does not get by owning it (only `READ_CONTROL` and
/// `WRITE_DAC`), and which a folder under `C:\` made by a person who isn't
/// elevated doesn't grant: there `Authenticated Users` have Modify and nothing
/// more. A folder made with the label in its security descriptor needs no such
/// right, as long as the label is no higher than the maker's own level, so a
/// cache that can't be labelled is made again that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowFolder {
    /// It was labelled Low already, by an earlier start.
    AlreadyLow,
    /// It didn't exist and was made with the label.
    Created,
    /// It existed and was labelled in place.
    Labelled,
    /// It existed, couldn't be labelled, and was replaced by a labelled one;
    /// its compiled modules are compiled again once.
    Replaced,
}

impl LowFolder {
    pub fn describe(self) -> &'static str {
        match self {
            LowFolder::AlreadyLow => "labelled Low (it already was)",
            LowFolder::Created => "labelled Low (made with the label by Yapfast)",
            LowFolder::Labelled => "labelled Low (labelled in place by Yapfast)",
            LowFolder::Replaced => {
                "labelled Low (the old cache could not be relabelled, so Yapfast made a new one with the label; plugins compile once again)"
            }
        }
    }
}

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
pub use live::{JobHandle, RawProcess, folder_is_low, launch, prepare_folders, prepare_low_folder};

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
        ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
        EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS,
        SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
        TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, FreeSid, GetSecurityDescriptorDacl,
        GetSecurityDescriptorSacl, GetTokenInformation, LABEL_SECURITY_INFORMATION, NO_INHERITANCE,
        PROTECTED_DACL_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        READ_CONTROL, WRITE_OWNER,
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
        GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, OpenProcessToken,
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::super::{Confine, Helper, Inner, Job, Process, Stderr};
    use super::{
        Access, CHILD_PROCESS_RESTRICTED, CONTAINER_DESCRIPTION, CONTAINER_DISPLAY, CONTAINER_NAME,
        CREATE_BREAKAWAY_FROM_JOB, CREATION_MITIGATIONS, DETACHED_PROCESS, Grant, JobPlan,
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
                let error = last_error();
                return Err(std::io::Error::new(
                    error.kind(),
                    format!("CreateJobObjectW: {error}"),
                ));
            }
            // SAFETY: a handle the call above returned, owned from here.
            let job = JobHandle(unsafe { OwnedHandle::from_raw_handle(handle) });
            job.set_memory(memory_bytes).map_err(|error| {
                std::io::Error::new(
                    error.kind(),
                    format!("the job's limits (kill on close, one process, memory): {error}"),
                )
            })?;
            // The desktop walls are worth a warning, not the job: without the
            // job the helper has no memory ceiling and outlives a crashed
            // Yapfast. The helper reports what the kernel holds either way.
            if let Err(error) = job.set_ui(super::UILIMIT_ALL) {
                tracing::warn!(%error, "the plugin helper's job refused its UI restrictions");
            }
            Ok(job)
        }

        /// Sets the job's UI restrictions to `bits`.
        fn set_ui(&self, bits: u32) -> std::io::Result<()> {
            let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: bits,
            };
            // SAFETY: a complete structure of the size passed.
            let set = unsafe {
                SetInformationJobObject(
                    self.0.as_raw_handle(),
                    JobObjectBasicUIRestrictions,
                    (&raw const ui).cast(),
                    std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
                )
            };
            if set == 0 {
                return Err(last_error());
            }
            Ok(())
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

        /// Labels the folder Low where the grant says so (first, since a
        /// folder that can't be labelled is made again), then gives it its
        /// DACL: Yapfast's own with this grant ([`super::own_dacl_sddl`]),
        /// or this grant added to what it has, with any ACE an older build
        /// gave the helper's package there taken away (that ACE alone keeps
        /// a Low token out).
        fn grant(&self, grant: &Grant) -> Result<()> {
            if grant.label_low {
                prepare_low_folder(&grant.path).map_err(|reason| anyhow!("{reason}"))?;
            }
            let all_packages =
                SidString::parse(super::ALL_PACKAGES_SID).map_err(|reason| anyhow!("{reason}"))?;
            let sid = match grant.who {
                super::Who::AllPackages => all_packages.0,
                super::Who::Package => self.0,
            };
            if grant.own {
                return set_own_dacl(&grant.path, &[(sid, grant.access.mask(), true)])
                    .map_err(|reason| anyhow!("{reason}"));
            }
            let revoke = (grant.who == super::Who::AllPackages).then_some(self.0);
            // Passing through is for the folder itself; what it holds keeps
            // its own ACL.
            let inheritance = if grant.access == super::Access::Traverse {
                NO_INHERITANCE
            } else {
                SUB_CONTAINERS_AND_OBJECTS_INHERIT
            };
            add_ace(&grant.path, sid, grant.access.mask(), inheritance, revoke)
                .map_err(|reason| anyhow!("{reason}"))
        }
    }

    /// A SID made from its string form, freed with it.
    struct SidString(PSID);

    impl SidString {
        fn parse(text: &str) -> std::result::Result<Self, String> {
            let wide_text = wide(OsStr::new(text));
            let mut sid: PSID = std::ptr::null_mut();
            // SAFETY: a NUL-terminated string; the SID is LocalAlloc'd.
            if unsafe { ConvertStringSidToSidW(wide_text.as_ptr(), &raw mut sid) } == 0 {
                return Err(format!(
                    "the SID {text} could not be made ({})",
                    last_error()
                ));
            }
            Ok(SidString(sid))
        }
    }

    impl Drop for SidString {
        fn drop(&mut self) {
            // SAFETY: a SID ConvertStringSidToSidW allocated.
            unsafe { LocalFree(self.0 as HLOCAL) };
        }
    }

    /// `sid` in its string form.
    fn sid_text(sid: PSID) -> std::result::Result<String, String> {
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a valid SID; the string is LocalAlloc'd and freed by `Local`.
        if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 || text.is_null() {
            return Err(format!("a SID could not be written out ({})", last_error()));
        }
        let text = Local(text.cast());
        Ok(utf16_z(text.0.cast()))
    }

    /// A NUL-terminated UTF-16 string as a `String`.
    fn utf16_z(start: *const u16) -> String {
        // SAFETY: the callers pass strings Windows made, NUL-terminated.
        unsafe {
            let mut length = 0;
            while *start.add(length) != 0 {
                length += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
        }
    }

    /// Parts `what` of a descriptor, written out as SDDL by Windows.
    fn descriptor_sddl(
        descriptor: *mut core::ffi::c_void,
        what: u32,
    ) -> std::result::Result<String, String> {
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a live descriptor; the string is LocalAlloc'd.
        let converted = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                1,
                what,
                &raw mut text,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 || text.is_null() {
            return Err(format!(
                "a descriptor could not be written out ({})",
                last_error()
            ));
        }
        let text = Local(text.cast());
        Ok(utf16_z(text.0.cast()))
    }

    /// Gives `path` Yapfast's own protected DACL ([`super::own_dacl_sddl`]),
    /// with `extras` granted, unless it has it already. What the folder holds
    /// inherits it, so nothing the folders above hold reaches a file here.
    /// Writing a DACL takes `WRITE_DAC`, which the folder's owner holds.
    fn set_own_dacl(path: &Path, extras: &[(PSID, u32, bool)]) -> std::result::Result<(), String> {
        let user = UserSid::current()?;
        let user = sid_text(user.sid())?;
        let mut texts = Vec::new();
        for (sid, mask, inherited) in extras {
            texts.push((sid_text(*sid)?, *mask, *inherited));
        }
        let extras: Vec<(&str, u32, bool)> = texts
            .iter()
            .map(|(sid, mask, inherited)| (sid.as_str(), *mask, *inherited))
            .collect();
        let sddl = super::own_dacl_sddl(&user, &extras);
        let wanted = descriptor(&sddl)?;
        let wanted_text = descriptor_sddl(wanted.0, DACL_SECURITY_INFORMATION)?;
        let name = wide(path.as_os_str());
        let mut current = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the descriptor is freed by `Local`.
        let read = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut current,
            )
        };
        let current = Local(current);
        if read == ERROR_SUCCESS
            && descriptor_sddl(current.0, DACL_SECURITY_INFORMATION)
                .is_ok_and(|text| super::is_own_dacl(&text, &wanted_text))
        {
            return Ok(());
        }
        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: a descriptor `descriptor` made; the out-parameters are
        // written by the call.
        if unsafe {
            GetSecurityDescriptorDacl(
                wanted.0,
                &raw mut present,
                &raw mut dacl,
                &raw mut defaulted,
            )
        } == 0
            || present == 0
        {
            return Err(format!(
                "Yapfast's DACL for `{}` could not be made",
                path.display()
            ));
        }
        // SAFETY: a NUL-terminated path and an ACL inside a live descriptor.
        let written = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        };
        if written != ERROR_SUCCESS {
            return Err(format!(
                "`{}` could not be given Yapfast's own DACL (error {written})",
                path.display()
            ));
        }
        Ok(())
    }

    /// The store and the cache as every start needs them, made by Yapfast at
    /// Medium before the self-test: the cache labelled Low
    /// ([`prepare_low_folder`]), and both with Yapfast's own DACL, the store
    /// also readable by ALL APPLICATION PACKAGES (the AppContainer reads it;
    /// a Low token outside it still can, which one package's ACE would
    /// prevent). The container's cache gets its grant at launch.
    pub fn prepare_folders(
        store: &Path,
        cache: &Path,
    ) -> std::result::Result<super::LowFolder, String> {
        std::fs::create_dir_all(store)
            .map_err(|error| format!("`{}` could not be made ({error})", store.display()))?;
        let all_packages = SidString::parse(super::ALL_PACKAGES_SID)?;
        set_own_dacl(store, &[(all_packages.0, super::Access::Read.mask(), true)])?;
        let label = prepare_low_folder(cache)?;
        // AppContainers pass through to the container's own cache inside;
        // this folder only, so they see nothing the Low helper keeps here.
        set_own_dacl(
            cache,
            &[(all_packages.0, super::Access::Traverse.mask(), false)],
        )?;
        Ok(label)
    }

    /// Adds an ACE granting `sid` `access` to `path`'s DACL, keeping every
    /// entry it has. Writing a DACL takes `WRITE_DAC`, which the folder's owner
    /// holds whatever the DACL says.
    fn add_ace(
        path: &Path,
        sid: PSID,
        access: u32,
        inheritance: u32,
        revoke: Option<PSID>,
    ) -> std::result::Result<(), String> {
        let name = wide(path.as_os_str());
        let mut old_dacl: *mut ACL = std::ptr::null_mut();
        let mut old_descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the out-parameters point into a
        // descriptor the call allocates, freed by `Local`.
        let read = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut old_dacl,
                std::ptr::null_mut(),
                &raw mut old_descriptor,
            )
        };
        let old_descriptor = Local(old_descriptor);
        if read != ERROR_SUCCESS {
            return Err(format!(
                "the ACL of `{}` could not be read (error {read})",
                path.display()
            ));
        }
        // Already there, and nothing to take away: no write, so a start
        // doesn't walk everything under the folder again.
        if let Ok(current) = descriptor_sddl(old_descriptor.0, DACL_SECURITY_INFORMATION) {
            let wanted = sid_text(sid).and_then(|sid| {
                let ace = super::ace_sddl(&sid, access, inheritance != NO_INHERITANCE);
                let written = descriptor(&format!("D:{ace}"))?;
                descriptor_sddl(written.0, DACL_SECURITY_INFORMATION)
            });
            let revoked_gone = match revoke {
                Some(revoked) => sid_text(revoked).is_ok_and(|sid| !current.contains(&sid)),
                None => true,
            };
            if let Ok(wanted) = wanted
                && let Some(ace) = wanted.get(wanted.find('(').unwrap_or(0)..)
                && current.contains(ace)
                && revoked_gone
            {
                return Ok(());
            }
        }
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: access,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: inheritance,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        };
        let mut entries = vec![entry];
        if let Some(revoked) = revoke {
            // Every ACE that names `revoked`, taken away.
            entries.push(EXPLICIT_ACCESS_W {
                grfAccessPermissions: 0,
                grfAccessMode: REVOKE_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: std::ptr::null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: revoked.cast(),
                },
            });
        }
        let mut new_dacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: complete entries, the old ACL from the live descriptor, and
        // a new ACL the call allocates, freed by `Local`.
        let merged = unsafe {
            SetEntriesInAclW(
                entries.len() as u32,
                entries.as_ptr(),
                old_dacl,
                &raw mut new_dacl,
            )
        };
        let new_dacl_owned = Local(new_dacl.cast());
        if merged != ERROR_SUCCESS {
            return Err(format!(
                "the ACL of `{}` could not be extended (error {merged})",
                path.display()
            ));
        }
        // SAFETY: a NUL-terminated path and a complete ACL.
        let written = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                new_dacl_owned.0.cast::<ACL>().cast_const(),
                std::ptr::null(),
            )
        };
        if written != ERROR_SUCCESS {
            return Err(format!(
                "the ACL of `{}` could not be written (error {written})",
                path.display()
            ));
        }
        Ok(())
    }

    /// A security descriptor made from SDDL, freed with it.
    fn descriptor(sddl: &str) -> std::result::Result<Local, String> {
        let text = wide(OsStr::new(sddl));
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated SDDL string; the descriptor is allocated
        // on success and freed by `Local`.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                1,
                &raw mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(format!(
                "the Low label could not be made ({})",
                last_error()
            ));
        }
        Ok(Local(descriptor))
    }

    /// `path`'s mandatory label as SDDL (`S:...`, empty when it has none).
    /// Reading it takes `READ_CONTROL`, which the owner always holds.
    fn label_sddl(path: &Path) -> std::result::Result<String, String> {
        let name = wide(path.as_os_str());
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the descriptor is LocalAlloc'd on
        // success and freed by `Local`.
        let code = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        let descriptor = Local(descriptor);
        if code != ERROR_SUCCESS {
            return Err(format!(
                "the label of `{}` could not be read (error {code})",
                path.display()
            ));
        }
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a descriptor the call above made; the string is LocalAlloc'd.
        let converted = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                1,
                LABEL_SECURITY_INFORMATION,
                &raw mut text,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 || text.is_null() {
            return Err(format!(
                "the label of `{}` could not be written out ({})",
                path.display(),
                last_error()
            ));
        }
        let text = Local(text.cast());
        // SAFETY: a NUL-terminated UTF-16 string the call made.
        let sddl = unsafe {
            let start = text.0.cast::<u16>();
            let mut length = 0;
            while *start.add(length) != 0 {
                length += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
        };
        Ok(sddl)
    }

    fn is_low(path: &Path) -> bool {
        folder_is_low(path)
    }

    /// Whether `path` carries the Low label the cache needs, read from the
    /// folder's own security (for the Windows tests and the log).
    pub fn folder_is_low(path: &Path) -> bool {
        label_sddl(path).is_ok_and(|sddl| super::has_low_label(&sddl))
    }

    /// Labels an existing `path` Low. `SetNamedSecurityInfoW` also carries
    /// the inheritable label down to what the folder holds, so it takes
    /// `WRITE_OWNER` on the folder and on each file in it. The Win32 error
    /// on failure.
    fn set_low_label(path: &Path) -> std::result::Result<(), u32> {
        let descriptor = descriptor(LOW_LABEL_SDDL).map_err(|_| 0u32)?;
        let mut present = 0;
        let mut defaulted = 0;
        let mut sacl: *mut ACL = std::ptr::null_mut();
        // SAFETY: a descriptor `descriptor` made; the out-parameters are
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
            return Err(0);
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
            return Err(error);
        }
        Ok(())
    }

    /// Makes the folder `path` with the Low label in its security descriptor
    /// (the DACL is inherited as for any folder). A process may give an
    /// object it creates a label up to its own level without `WRITE_OWNER`,
    /// which is how a Medium Yapfast makes a Low folder anywhere it may make a
    /// folder at all.
    fn create_low_folder(path: &Path) -> std::result::Result<(), String> {
        let descriptor = descriptor(LOW_LABEL_SDDL)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let name = wide(path.as_os_str());
        // SAFETY: a NUL-terminated path and complete attributes whose
        // descriptor lives across the call.
        if unsafe { CreateDirectoryW(name.as_ptr(), &raw const attributes) } == 0 {
            let refused = last_error();
            // A Windows that refuses a SACL at creation (it asks for a
            // privilege, 1314): the plain folder, labelled below.
            std::fs::create_dir(path).map_err(|error| {
                format!(
                    "`{}` could not be made ({refused} with the Low label, {error} without)",
                    path.display()
                )
            })?;
        }
        if is_low(path) {
            return Ok(());
        }
        // Made, but without the label: Yapfast owns the new, empty folder,
        // and an owner may write its DACL whatever it says, so it grants
        // itself WRITE_OWNER there, which is what labelling takes.
        let user = UserSid::current()?;
        add_ace(
            path,
            user.sid(),
            WRITE_OWNER | READ_CONTROL,
            NO_INHERITANCE,
            None,
        )?;
        set_low_label(path).map_err(|error| {
            format!(
                "`{}` was made but could not be labelled Low (error {error})",
                path.display()
            )
        })
    }

    /// The token user's SID of this process, in the buffer it was read into.
    struct UserSid(Vec<u64>);

    impl UserSid {
        fn current() -> std::result::Result<Self, String> {
            let mut token: HANDLE = std::ptr::null_mut();
            // SAFETY: the pseudo-handle of this process; `token` is written on
            // success and owned below.
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
                return Err(format!(
                    "Yapfast's token could not be read ({})",
                    last_error()
                ));
            }
            // SAFETY: a handle the call above opened.
            let token = unsafe { OwnedHandle::from_raw_handle(token) };
            let mut needed = 0;
            // SAFETY: a size query.
            unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    std::ptr::null_mut(),
                    0,
                    &raw mut needed,
                );
            }
            // u64s, so the SID inside is aligned as TOKEN_USER wants.
            let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
            // SAFETY: a buffer at least as large as the first call asked for.
            if unsafe {
                GetTokenInformation(
                    token.as_raw_handle(),
                    TokenUser,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * 8) as u32,
                    &raw mut needed,
                )
            } == 0
            {
                return Err(format!(
                    "Yapfast's user could not be read ({})",
                    last_error()
                ));
            }
            Ok(UserSid(buffer))
        }

        fn sid(&self) -> PSID {
            // SAFETY: the buffer holds a TOKEN_USER the call wrote.
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }
    }

    /// Makes sure `path`, the helper's compile cache, is a folder labelled Low
    /// (inherited by what it holds), so a Low-integrity helper, an
    /// AppContainer's included, may write it. Run by Yapfast at Medium before
    /// the helper starts: a Low process can relabel nothing.
    ///
    /// A folder labelled Low already is left alone, so a later start needs no
    /// right beyond reading its security. A missing one is made with the label.
    /// An existing one is labelled in place where Yapfast holds `WRITE_OWNER`
    /// (a profile folder, where the person has Full control); elsewhere (a
    /// folder under `C:\`, where the person has Modify) it is moved aside, a
    /// labelled one is made in its place, and the old one is deleted: it holds
    /// compiled modules only, which are compiled again.
    pub fn prepare_low_folder(path: &Path) -> std::result::Result<super::LowFolder, String> {
        use super::LowFolder;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("`{}` could not be made ({error})", parent.display()))?;
            remove_replaced(parent, path);
        }
        if !path.exists() {
            match create_low_folder(path) {
                Ok(()) => return Ok(LowFolder::Created),
                // Made by someone else meanwhile: treat it as existing.
                Err(_) if path.is_dir() => {}
                Err(reason) => return Err(reason),
            }
        }
        if is_low(path) {
            return Ok(LowFolder::AlreadyLow);
        }
        let in_place = match set_low_label(path) {
            Ok(()) if is_low(path) => return Ok(LowFolder::Labelled),
            Ok(()) => "it reads back without the label".to_owned(),
            Err(error) => format!("error {error}"),
        };
        let aside = replaced_name(path);
        std::fs::rename(path, &aside).map_err(|error| {
            format!(
                "`{}` could not be labelled Low ({in_place}) nor moved aside to be made again ({error})",
                path.display()
            )
        })?;
        let made = create_low_folder(path);
        // Compiled modules only; what can't be deleted now is retried at the
        // next start.
        let _ = std::fs::remove_dir_all(&aside);
        made.map(|()| LowFolder::Replaced).map_err(|reason| {
            format!(
                "`{}` could not be labelled Low ({in_place}) nor made again with the label ({reason})",
                path.display()
            )
        })
    }

    /// Where a cache that couldn't be labelled is moved before it is deleted.
    fn replaced_name(path: &Path) -> std::path::PathBuf {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".replaced-{millis}"));
        path.with_file_name(name)
    }

    /// Deletes what an earlier start moved aside and couldn't delete then.
    fn remove_replaced(parent: &Path, path: &Path) {
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            return;
        };
        let prefix = format!("{name}.replaced-");
        let Ok(entries) = std::fs::read_dir(parent) else {
            return;
        };
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|other| other.starts_with(&prefix))
            {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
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
            Stderr::Pipe(pipe) => inheritable_copy(pipe.as_raw_handle()),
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
                // A folder above the cache that refuses the pass-through
                // grant matters only to a token without "bypass traverse
                // checking"; if the container needs it, its self-test says.
                match grant.access {
                    Access::ReadExecute => {
                        tracing::debug!(%error, "the helper's folder keeps its ACL");
                    }
                    Access::Traverse => {
                        tracing::warn!(%error, "a folder above the plugin cache keeps its ACL");
                    }
                    Access::Read | Access::ReadWrite => return Err(error),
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
                DETACHED_PROCESS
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
            let error = last_error();
            // 203: the block lacked a variable the AppContainer start looks
            // up; say which were given, so the check names the gap.
            let given = if error.raw_os_error() == Some(203) {
                let names: Vec<String> = environment
                    .iter()
                    .map(|(key, _)| key.to_string_lossy().into_owned())
                    .collect();
                format!(" (the environment given: {})", names.join(", "))
            } else {
                String::new()
            };
            return Err(anyhow!(
                "could not start {} in an AppContainer: {error}{given}",
                program.display(),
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
        // Windows 10's valid UI bits: no IME (0x100), no INJECTION (0x200).
        assert_eq!(UILIMIT_ALL, 0xff);
        // Nothing that caps time: a plugin may run all day.
        assert_eq!(plan.limit_flags & 0x2, 0, "no per-process time limit");
        assert_eq!(plan.limit_flags & 0x4, 0, "no per-job time limit");
    }

    #[test]
    fn the_grants_are_the_helper_folder_the_store_and_the_cache_only() {
        // Built with `join`, so the test reads the same on a Linux runner,
        // where a backslash is not a separator.
        let data = PathBuf::from("Users").join("a").join("yapfast");
        let plugins = data.join("plugins");
        let confine = Confine {
            store: plugins.join("store"),
            cache: container_cache(&plugins.join("cache")),
            memory_bytes: 1,
        };
        let install = PathBuf::from("Program Files").join("Yapfast");
        let list = grants(&install.join("yapfast-plugins.exe"), &confine);
        let paths: Vec<&PathBuf> = list.iter().map(|grant| &grant.path).collect();
        assert_eq!(
            paths,
            [
                &install,
                &plugins,
                &plugins.join("cache"),
                &confine.store,
                &confine.cache
            ]
        );
        assert_eq!(list[0].access, Access::ReadExecute);
        // What a Low helper outside the container also reads is never
        // granted to one package: that ACE alone denies a Low token.
        assert_eq!(list[0].who, Who::AllPackages);
        assert!(!list[0].own, "the install folder keeps its own ACL");
        // The folders above the container's cache: passed through only,
        // by ALL APPLICATION PACKAGES, nothing written there.
        for grant in &list[1..3] {
            assert_eq!(grant.access, Access::Traverse);
            assert_eq!(grant.who, Who::AllPackages);
            assert!(!grant.own && !grant.label_low);
        }
        assert_eq!(Access::Traverse.mask() & 0x1, 0, "no listing");
        assert_eq!(
            Access::Traverse.mask() & 0x0012_0116 & !0x0012_0000,
            0,
            "no writing"
        );
        assert_eq!(list[3].access, Access::Read);
        assert_eq!(list[3].who, Who::AllPackages);
        assert!(list[3].own, "the store's DACL is Yapfast's own");
        assert!(!list[3].label_low, "the store stays Medium: only read");
        assert_eq!(list[4].access, Access::ReadWrite);
        // Writable cache: only this package, never every AppContainer app.
        assert_eq!(list[4].who, Who::Package);
        assert!(list[4].own);
        assert!(
            list[4].label_low,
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

    #[test]
    fn yapfast_s_own_dacl_is_protected_and_names_only_its_own() {
        let sddl = own_dacl_sddl(
            "S-1-5-21-1-2-3-1001",
            &[(ALL_PACKAGES_SID, Access::Read.mask(), true)],
        );
        assert_eq!(
            sddl,
            "D:P(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x120089;;;S-1-15-2-1)"
        );
        assert!(!own_dacl_sddl("S-1-5-21-1-2-3-1001", &[]).contains("S-1-15"));
        // The cache root: passed through by AppContainers, this folder only.
        assert!(
            own_dacl_sddl(
                "S-1-5-21-1-2-3-1001",
                &[(ALL_PACKAGES_SID, Access::Traverse.mask(), false)]
            )
            .ends_with("(A;;0x1000a0;;;S-1-15-2-1)")
        );
        assert_eq!(Access::ReadExecute.mask(), 0x1200a9);
        assert_eq!(Access::ReadWrite.mask(), 0x13019f);
    }

    /// The masks are the SDK's, where the SDK is at hand.
    #[cfg(windows)]
    #[test]
    fn the_access_masks_are_the_sdk_s() {
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        };
        assert_eq!(Access::Read.mask(), FILE_GENERIC_READ);
        assert_eq!(
            Access::ReadExecute.mask(),
            FILE_GENERIC_READ | FILE_GENERIC_EXECUTE
        );
        assert_eq!(
            Access::ReadWrite.mask(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE
        );
    }

    #[test]
    fn a_dacl_reads_as_ours_only_when_protected_with_the_same_aces() {
        let wanted = "D:P(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
        // Windows writes it back with AI and its own order.
        assert!(is_own_dacl(
            "O:S-1-5-21-1-2-3-1001D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-5-21-1-2-3-1001)",
            wanted
        ));
        // Not protected: what the parent holds still reaches in.
        assert!(!is_own_dacl(
            "D:AI(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
            wanted
        ));
        // A package ACE more (an older build's grant).
        assert!(!is_own_dacl(
            "D:PAI(A;OICI;FA;;;S-1-5-21-1-2-3-1001)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FR;;;S-1-15-2-9-9)",
            wanted
        ));
        assert!(!is_own_dacl("", wanted));
    }

    #[test]
    fn the_low_label_the_cache_is_made_with_reads_back_as_low() {
        assert!(has_low_label(LOW_LABEL_SDDL));
        // As Windows writes it back: inherited, auto-inherited SACL.
        assert!(has_low_label("S:AI(ML;OICIID;NW;;;LW)"));
        assert!(has_low_label(
            "O:S-1-5-21-1-2-3-1001D:(A;;FA;;;SY)S:(ML;CIOI;NW;;;S-1-16-4096)"
        ));
        // No rights field means no-write-up, the default policy.
        assert!(has_low_label("S:(ML;OICI;;;;LW)"));
    }

    #[test]
    fn a_label_that_does_not_make_the_cache_writable_at_low_is_not_low() {
        // None at all: Medium by default.
        assert!(!has_low_label(""));
        assert!(!has_low_label("D:(A;OICI;FA;;;SY)"));
        // The folder alone: a file the helper makes in it would be Medium.
        assert!(!has_low_label("S:(ML;;NW;;;LW)"));
        assert!(!has_low_label("S:(ML;OI;NW;;;LW)"));
        // For what it holds only, not the folder.
        assert!(!has_low_label("S:(ML;OICIIO;NW;;;LW)"));
        assert!(!has_low_label("S:(ML;IOOICI;NW;;;LW)"));
        // Medium or High.
        assert!(!has_low_label("S:(ML;OICI;NW;;;ME)"));
        assert!(!has_low_label("S:(ML;OICI;NW;;;HI)"));
        // An audit ACE for Low is not a label.
        assert!(!has_low_label("S:(AU;OICI;FA;;;LW)"));
        // Broken text.
        assert!(!has_low_label("S:(ML;OICI"));
    }

    #[test]
    fn each_way_the_cache_got_its_label_says_it_is_low() {
        for outcome in [
            LowFolder::AlreadyLow,
            LowFolder::Created,
            LowFolder::Labelled,
            LowFolder::Replaced,
        ] {
            assert!(
                outcome.describe().starts_with("labelled Low"),
                "{outcome:?}"
            );
        }
        assert!(
            LowFolder::Replaced
                .describe()
                .contains("compile once again")
        );
    }
}
