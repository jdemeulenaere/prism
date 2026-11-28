//! Starting cargo without `std::process::Command` (D20 of `rust-packages`).
//!
//! Linking `std::process::Command` into an executable costs every launch of it about 1.7 M
//! instructions on macOS, whether or not a command is ever started: measured with
//! `/usr/bin/time -l` on a Rust program that only references `Command::new(..).status()` behind
//! a condition that is never true (16.5 M instructions retired against 14.8 M), and on `prism
//! --version` (37.8 M against 36.1 M). Even importing `posix_spawnp`, `waitpid` and the file
//! actions costs every launch about 0.45 M, so they are resolved with `dlsym` at the first spawn
//! ([`Functions`]), and cargo is started through them: the child runs in
//! `directory`, with the environment given, its output written to a file, and the call waits
//! for it.

use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The opaque `posix_spawn_file_actions_t`: a pointer on macOS, 80 bytes on Linux; this is large
/// and aligned enough for either.
#[repr(C, align(16))]
struct FileActions([u8; 128]);

type Actions = *mut FileActions;
type Text = *const std::ffi::c_char;

/// The C functions the spawn calls, resolved by name at the first spawn. They are not imported:
/// an executable binds each import at launch, and these, which the C library re-exports from
/// its parts, cost about 0.45 M instructions at every launch of `prism` (measured on
/// `prism --version`: 36.5 M against 36.1 M), for a call few runs make.
struct Functions {
    init: unsafe extern "C" fn(Actions) -> i32,
    destroy: unsafe extern "C" fn(Actions) -> i32,
    add_open: unsafe extern "C" fn(Actions, i32, Text, i32, u32) -> i32,
    add_dup2: unsafe extern "C" fn(Actions, i32, i32) -> i32,
    add_chdir: unsafe extern "C" fn(Actions, Text) -> i32,
    spawn: unsafe extern "C" fn(
        *mut i32,
        Text,
        *const FileActions,
        *const std::ffi::c_void,
        *const Text,
        *const Text,
    ) -> i32,
    wait: unsafe extern "C" fn(i32, *mut i32, i32) -> i32,
}

extern "C" {
    fn dlsym(handle: *mut std::ffi::c_void, name: Text) -> *mut std::ffi::c_void;
}

/// `RTLD_DEFAULT`: every image of the process.
#[cfg(target_vendor = "apple")]
const DEFAULT_HANDLE: *mut std::ffi::c_void = -2isize as *mut std::ffi::c_void;
#[cfg(not(target_vendor = "apple"))]
const DEFAULT_HANDLE: *mut std::ffi::c_void = std::ptr::null_mut();

/// The function at `address`, of the type `F` the caller names.
///
/// # Safety
///
/// `address` must be a function of type `F`, a function pointer.
unsafe fn entry<F: Copy>(address: *mut std::ffi::c_void) -> F {
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of_val(&address));
    // SAFETY: a function pointer has the size and representation of an address.
    unsafe { std::mem::transmute_copy::<*mut std::ffi::c_void, F>(&address) }
}

fn functions() -> std::io::Result<&'static Functions> {
    static FUNCTIONS: std::sync::OnceLock<Option<Functions>> = std::sync::OnceLock::new();
    FUNCTIONS
        .get_or_init(|| {
            let find = |name: &std::ffi::CStr| {
                // SAFETY: `dlsym` with the default handle and a C string.
                let address = unsafe { dlsym(DEFAULT_HANDLE, name.as_ptr()) };
                (!address.is_null()).then_some(address)
            };
            // SAFETY: each address is the C library's function of that name, whose signature
            // is the one the field declares (POSIX, and `addchdir_np` on macOS and glibc).
            unsafe {
                Some(Functions {
                    init: entry(find(c"posix_spawn_file_actions_init")?),
                    destroy: entry(find(c"posix_spawn_file_actions_destroy")?),
                    add_open: entry(find(c"posix_spawn_file_actions_addopen")?),
                    add_dup2: entry(find(c"posix_spawn_file_actions_adddup2")?),
                    add_chdir: entry(find(c"posix_spawn_file_actions_addchdir_np")?),
                    spawn: entry(find(c"posix_spawnp")?),
                    wait: entry(find(c"waitpid")?),
                })
            }
        })
        .as_ref()
        .ok_or_else(|| std::io::Error::other("the C library lacks posix_spawn"))
}

#[cfg(target_vendor = "apple")]
const OPEN_FLAGS: i32 = 0x0001 | 0x0200 | 0x0400; // O_WRONLY | O_CREAT | O_TRUNC
#[cfg(not(target_vendor = "apple"))]
const OPEN_FLAGS: i32 = 0o1 | 0o100 | 0o1000; // O_WRONLY | O_CREAT | O_TRUNC
/// `O_RDONLY` on every target.
const READ_ONLY: i32 = 0;

fn c_string(text: &OsStr) -> std::io::Result<CString> {
    CString::new(text.as_bytes()).map_err(|_| std::io::Error::other("a NUL byte in an argument"))
}

/// Runs `program` with `arguments` in `directory`, with `environment`, its standard output and
/// error written to `output`: whether it exited with status 0.
pub fn run(
    program: &OsStr,
    arguments: &[&OsStr],
    directory: &Path,
    environment: &[(OsString, OsString)],
    output: &Path,
) -> std::io::Result<bool> {
    let program = c_string(program)?;
    let mut argument_strings = vec![program.clone()];
    for argument in arguments {
        argument_strings.push(c_string(argument)?);
    }
    let mut argument_pointers: Vec<*const std::ffi::c_char> =
        argument_strings.iter().map(|text| text.as_ptr()).collect();
    argument_pointers.push(std::ptr::null());
    let mut environment_strings = Vec::with_capacity(environment.len());
    for (name, value) in environment {
        let mut entry = name.clone();
        entry.push("=");
        entry.push(value);
        environment_strings.push(c_string(&entry)?);
    }
    let mut environment_pointers: Vec<*const std::ffi::c_char> = environment_strings
        .iter()
        .map(|text| text.as_ptr())
        .collect();
    environment_pointers.push(std::ptr::null());
    let directory = c_string(directory.as_os_str())?;
    let output = c_string(output.as_os_str())?;
    let null_device = c_string(OsStr::new("/dev/null"))?;

    let failed = |code: i32| std::io::Error::from_raw_os_error(code);
    let c = functions()?;
    let mut actions = FileActions([0; 128]);
    // SAFETY: `actions` is a zeroed buffer large and aligned enough for the platform's type; it
    // is initialized before use and destroyed after, and every string it is given outlives the
    // spawn, which copies what it needs. The argument and environment arrays end with null.
    unsafe {
        let code = (c.init)(&mut actions);
        if code != 0 {
            return Err(failed(code));
        }
        let spawned = (|| {
            let codes = [
                (c.add_open)(&mut actions, 0, null_device.as_ptr(), READ_ONLY, 0),
                (c.add_open)(&mut actions, 1, output.as_ptr(), OPEN_FLAGS, 0o644),
                (c.add_dup2)(&mut actions, 1, 2),
                (c.add_chdir)(&mut actions, directory.as_ptr()),
            ];
            if let Some(code) = codes.into_iter().find(|code| *code != 0) {
                return Err(failed(code));
            }
            let mut process = 0;
            let code = (c.spawn)(
                &mut process,
                program.as_ptr(),
                &actions,
                std::ptr::null(),
                argument_pointers.as_ptr(),
                environment_pointers.as_ptr(),
            );
            if code != 0 {
                return Err(failed(code));
            }
            Ok(process)
        })();
        (c.destroy)(&mut actions);
        let process = spawned?;
        let mut status = 0;
        loop {
            if (c.wait)(process, &mut status, 0) == process {
                break;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        // Exited (no signal), with status 0.
        Ok(status & 0x7f == 0 && (status >> 8) & 0xff == 0)
    }
}

/// Replaces the current process with `program` run with `arguments` (`argv`, starting with the
/// program name as `std::env::args_os` gives it), inheriting the environment, working directory
/// and open file descriptors (D7 and D20 of `rust-packages`). Resolved with `dlsym` on first
/// call so `prism` binds no extra symbol at launch. Returns only if `execv` fails.
pub fn replace_process(program: &OsStr, arguments: &[&OsStr]) -> std::io::Error {
    type Execv = unsafe extern "C" fn(Text, *const Text) -> i32;
    static EXECV: std::sync::OnceLock<Option<Execv>> = std::sync::OnceLock::new();
    let Some(execv) = *EXECV.get_or_init(|| {
        // SAFETY: `dlsym` with the default handle and a C string; `execv` has the POSIX
        // signature `(const char *, char *const argv[]) -> int`.
        let address = unsafe { dlsym(DEFAULT_HANDLE, c"execv".as_ptr()) };
        (!address.is_null()).then(|| unsafe { entry::<Execv>(address) })
    }) else {
        return std::io::Error::other("the C library lacks execv");
    };
    let program = match c_string(program) {
        Ok(program) => program,
        Err(error) => return error,
    };
    let mut argument_strings = Vec::with_capacity(arguments.len().max(1));
    for argument in arguments {
        match c_string(argument) {
            Ok(text) => argument_strings.push(text),
            Err(error) => return error,
        }
    }
    if argument_strings.is_empty() {
        argument_strings.push(program.clone());
    }
    let mut argument_pointers: Vec<Text> =
        argument_strings.iter().map(|text| text.as_ptr()).collect();
    argument_pointers.push(std::ptr::null());
    // SAFETY: `program` is a NUL-terminated C string and `argument_pointers` is a
    // null-terminated array of NUL-terminated C strings that outlive the call.
    unsafe {
        execv(program.as_ptr(), argument_pointers.as_ptr());
    }
    std::io::Error::last_os_error()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_runs_in_its_directory_with_its_environment() {
        let directory = std::env::temp_dir().join(format!("prism-spawn-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let output = directory.join("output.txt");
        let environment = vec![(OsString::from("GREETING"), OsString::from("hello"))];
        let succeeded = run(
            OsStr::new("sh"),
            &[
                OsStr::new("-c"),
                OsStr::new("echo $GREETING; pwd; echo oops >&2"),
            ],
            &directory,
            &[
                environment[0].clone(),
                (OsString::from("PATH"), std::env::var_os("PATH").unwrap()),
            ],
            &output,
        )
        .unwrap();
        assert!(succeeded);
        let text = std::fs::read_to_string(&output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "hello");
        assert!(lines[1].ends_with(&format!("prism-spawn-{}", std::process::id())));
        assert_eq!(lines[2], "oops");
        let failed = run(
            OsStr::new("sh"),
            &[OsStr::new("-c"), OsStr::new("exit 3")],
            &directory,
            &environment,
            &output,
        )
        .unwrap();
        assert!(!failed);
        assert!(run(
            OsStr::new("/no/such/program"),
            &[],
            &directory,
            &[],
            &output
        )
        .is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn replace_process_reports_missing_program() {
        let error = replace_process(
            OsStr::new("/no/such/program"),
            &[OsStr::new("/no/such/program")],
        );
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        let nul = replace_process(OsStr::new("bad\0name"), &[]);
        assert_eq!(nul.kind(), std::io::ErrorKind::Other);
    }
}
