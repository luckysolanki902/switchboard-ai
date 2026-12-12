//! Starts a vendor app as its own responsible process.
//!
//! macOS charges privacy requests (microphone, camera, calendars and so on) to the responsible
//! process, which a plain child inherits from its parent. A vendor app started that way is judged
//! by this manager's Info.plist and permissions, and macOS ends it the moment it asks for
//! something the manager does not declare, such as the microphone for voice mode. Disclaiming
//! responsibility at spawn time makes each started app answer for itself, exactly as if it had
//! been opened from Finder, however many profiles are running.

use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, OsString},
    io,
    mem::MaybeUninit,
    os::unix::ffi::{OsStrExt, OsStringExt},
    process::Command,
    ptr,
};

type SetDisclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, libc::c_int) -> libc::c_int;

const SET_DISCLAIM: &CStr = c"responsibility_spawnattrs_setdisclaim";
const DEV_NULL: &CStr = c"/dev/null";

pub(super) struct Child(libc::pid_t);

impl Child {
    #[cfg(test)]
    pub(super) fn id(&self) -> libc::pid_t {
        self.0
    }

    /// Reaps the process and returns its raw wait status.
    pub(super) fn wait(self) -> io::Result<libc::c_int> {
        let mut status = 0;
        loop {
            if unsafe { libc::waitpid(self.0, &mut status, 0) } == self.0 {
                return Ok(status);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut attributes = MaybeUninit::uninit();
        check(unsafe { libc::posix_spawnattr_init(attributes.as_mut_ptr()) })?;
        Ok(Self(unsafe { attributes.assume_init() }))
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

struct FileActions(libc::posix_spawn_file_actions_t);

impl FileActions {
    fn new() -> io::Result<Self> {
        let mut actions = MaybeUninit::uninit();
        check(unsafe { libc::posix_spawn_file_actions_init(actions.as_mut_ptr()) })?;
        Ok(Self(unsafe { actions.assume_init() }))
    }
}

impl Drop for FileActions {
    fn drop(&mut self) {
        unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
    }
}

fn check(code: libc::c_int) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

fn c_string(bytes: Vec<u8>) -> io::Result<CString> {
    CString::new(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "A launch value contains a nul byte",
        )
    })
}

/// The environment `Command::spawn` would pass: the inherited one with the command's changes.
fn environment(command: &Command) -> io::Result<Vec<CString>> {
    let mut variables: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => variables.insert(key.to_owned(), value.to_owned()),
            None => variables.remove(key),
        };
    }
    variables
        .into_iter()
        .map(|(key, value)| {
            let mut entry = key.into_vec();
            entry.push(b'=');
            entry.extend(value.into_vec());
            c_string(entry)
        })
        .collect()
}

fn pointers(values: &[CString]) -> Vec<*mut libc::c_char> {
    values
        .iter()
        .map(|value| value.as_ptr().cast_mut())
        .chain([ptr::null_mut()])
        .collect()
}

/// Starts the command's program, given as a path, with its arguments and environment. Standard
/// streams go to `/dev/null` and no other descriptor is inherited.
pub(super) fn spawn(command: &Command) -> io::Result<Child> {
    let program = c_string(command.get_program().as_bytes().to_vec())?;
    let mut arguments = vec![program.clone()];
    for argument in command.get_args() {
        arguments.push(c_string(argument.as_bytes().to_vec())?);
    }
    let environment = environment(command)?;
    let argv = pointers(&arguments);
    let envp = pointers(&environment);

    let mut attributes = Attributes::new()?;
    let mut actions = FileActions::new()?;
    let mut pid = 0;
    unsafe {
        // Match `Command::spawn`: the app starts with no blocked signals and default SIGPIPE.
        let mut unblocked = MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(unblocked.as_mut_ptr());
        check(libc::posix_spawnattr_setsigmask(
            &mut attributes.0,
            unblocked.as_ptr(),
        ))?;
        let mut defaults = MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(defaults.as_mut_ptr());
        libc::sigaddset(defaults.as_mut_ptr(), libc::SIGPIPE);
        check(libc::posix_spawnattr_setsigdefault(
            &mut attributes.0,
            defaults.as_ptr(),
        ))?;
        let flags = libc::POSIX_SPAWN_SETSIGMASK
            | libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        check(libc::posix_spawnattr_setflags(
            &mut attributes.0,
            flags as libc::c_short,
        ))?;

        // The call is missing before macOS 10.14, where a started app keeps the old behavior.
        let disclaim = libc::dlsym(libc::RTLD_DEFAULT, SET_DISCLAIM.as_ptr());
        if !disclaim.is_null() {
            let disclaim: SetDisclaim = std::mem::transmute(disclaim);
            check(disclaim(&mut attributes.0, 1))?;
        }

        for (descriptor, mode) in [
            (libc::STDIN_FILENO, libc::O_RDONLY),
            (libc::STDOUT_FILENO, libc::O_WRONLY),
            (libc::STDERR_FILENO, libc::O_WRONLY),
        ] {
            check(libc::posix_spawn_file_actions_addopen(
                &mut actions.0,
                descriptor,
                DEV_NULL.as_ptr(),
                mode,
                0,
            ))?;
        }

        check(libc::posix_spawn(
            &mut pid,
            program.as_ptr(),
            &actions.0,
            &attributes.0,
            argv.as_ptr(),
            envp.as_ptr(),
        ))?;
    }
    Ok(Child(pid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    type ResponsiblePid = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;

    fn responsible_pid(pid: libc::pid_t) -> Option<libc::pid_t> {
        let lookup = unsafe {
            libc::dlsym(
                libc::RTLD_DEFAULT,
                c"responsibility_get_pid_responsible_for_pid".as_ptr(),
            )
        };
        if lookup.is_null() {
            return None;
        }
        let lookup: ResponsiblePid = unsafe { std::mem::transmute(lookup) };
        Some(unsafe { lookup(pid) })
    }

    fn script(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn started_app_receives_arguments_and_the_adjusted_environment() {
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("fake app");
        let output = dir.path().join("out.txt");
        script(
            &executable,
            r#"printf '%s\n%s\n%s\n%s\n' "$1" "$2" "${PROBE_SET-unset}" "${HOME-unset}" > "$PROBE_OUT"
printf '%s\n' "${PATH-unset}" >> "$PROBE_OUT""#,
        );
        let mut command = Command::new(&executable);
        command
            .arg("--user-data-dir=/tmp/a profile")
            .arg("second")
            .env("PROBE_OUT", &output)
            .env("PROBE_SET", "value with spaces")
            .env_remove("HOME");
        let status = spawn(&command).unwrap().wait().unwrap();
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
        let lines = fs::read_to_string(output).unwrap();
        assert_eq!(
            lines.lines().collect::<Vec<_>>(),
            [
                "--user-data-dir=/tmp/a profile",
                "second",
                "value with spaces",
                "unset",
                std::env::var("PATH").unwrap().as_str(),
            ]
        );
    }

    #[test]
    fn started_app_is_its_own_responsible_process() {
        let Some(own) = responsible_pid(unsafe { libc::getpid() }) else {
            return;
        };
        let mut plain = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let inherited = responsible_pid(plain.id() as libc::pid_t);
        plain.kill().unwrap();
        plain.wait().unwrap();
        // A plain child answers to whoever this test answers to.
        assert_eq!(inherited, Some(own));

        let mut command = Command::new("/bin/sleep");
        command.arg("30");
        let child = spawn(&command).unwrap();
        let responsible = responsible_pid(child.id());
        unsafe { libc::kill(child.id(), libc::SIGKILL) };
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(responsible, Some(pid));
    }

    #[test]
    fn missing_program_is_reported() {
        let command = Command::new("/nonexistent/switchboard-fixture");
        assert_eq!(
            spawn(&command).err().map(|error| error.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }
}
