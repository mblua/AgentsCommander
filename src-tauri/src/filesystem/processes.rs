//! Filesystem inputs for process liveness probes.

#[cfg(target_os = "linux")]
pub(crate) fn read_process_stat(pid: libc::pid_t) -> std::io::Result<String> {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
}

#[cfg(target_os = "linux")]
pub(crate) fn wayland_socket_metadata(
    path: &std::path::Path,
) -> std::io::Result<std::fs::Metadata> {
    std::fs::metadata(path)
}

#[cfg(target_os = "linux")]
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
};
#[cfg(target_os = "linux")]
pub(crate) type FileId = (u64, u64);
#[cfg(target_os = "linux")]
pub(crate) const PROC_TREE_LIMIT: usize = 4096;
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StdinKind {
    Fifo(FileId),
    Socket(FileId),
    Other,
}
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub(crate) struct ProcNode {
    pub state: char,
    pub session: u32,
    pub start: u64,
    pub stdin: StdinKind,
    pub sender: bool,
    pub children: Vec<u32>,
    pub exe: Option<(PathBuf, FileId)>,
    pub waiting: bool,
}
#[cfg(target_os = "linux")]
#[derive(Clone)]
pub(crate) enum NodeRead {
    Vanished,
    Unreadable(&'static str),
    Node(ProcNode),
}
#[cfg(target_os = "linux")]
#[derive(Default)]
pub(crate) struct TreeScan {
    pub root_present: bool,
    pub work: usize,
    pub uncertain: Option<&'static str>,
    pub first: Option<(u32, u64, Option<&'static str>)>,
}
#[cfg(target_os = "linux")]
pub(crate) struct SenderMatch {
    exe: FileId,
    token: String,
    to: String,
}

#[cfg(target_os = "linux")]
fn identity(m: &fs::Metadata) -> FileId {
    (m.dev(), m.ino())
}
#[cfg(target_os = "linux")]
pub(crate) fn executable(path: &Path) -> Option<FileId> {
    let m = fs::metadata(path).ok()?;
    (m.is_file() && m.mode() & 0o111 != 0).then(|| identity(&m))
}
#[cfg(target_os = "linux")]
pub(crate) fn canonical(path: &str) -> bool {
    fs::canonicalize(path).is_ok_and(|p| p.as_os_str() == path)
}
#[cfg(target_os = "linux")]
pub(crate) fn sender_match_for(exe: &Path, token: String, to: String) -> Option<SenderMatch> {
    Some(SenderMatch {
        exe: executable(exe)?,
        token,
        to,
    })
}
#[cfg(target_os = "linux")]
fn is_sender_argv(bytes: &[u8], token: &str, to: &str) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut args = text.strip_suffix('\0').unwrap_or(text).split('\0');
    if args.next().is_none() || args.next() != Some("send") {
        return false;
    }
    #[cfg(test)]
    {
        let mut rest = args.clone();
        if rest.next() == Some("--exact")
            && rest.next() == Some("pty::local_backend::tests::detached_work::sender_stand_in")
            && rest.next() == Some("--test-threads=1")
            && rest.next() == Some("--")
        {
            args = rest;
        }
    }
    let mut seen = HashSet::new();
    while let Some(arg) = args.next() {
        let (key, val) = match arg.split_once('=') {
            Some(pair) => pair,
            None => {
                let Some(value) = args.next() else {
                    return false;
                };
                (arg, value)
            }
        };
        if !seen.insert(key) || val.trim().is_empty() || val.starts_with("--") {
            return false;
        }
        let valid = match key {
            "--token" => val == token,
            "--to" => val == to,
            "--mode" => val == "wake",
            "--send" => Path::new(val).file_name().is_some_and(|n| n == val),
            "--root" => true,
            _ => false,
        };
        if !valid {
            return false;
        }
    }
    ["--token", "--to", "--send"]
        .iter()
        .all(|k| seen.contains(k))
}

#[cfg(target_os = "linux")]
fn support(children: io::Result<()>, proc_ok: impl FnOnce() -> io::Result<()>) -> io::Result<bool> {
    match children {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => proc_ok().map(|()| false),
        Err(e) => Err(e),
    }
}
#[cfg(target_os = "linux")]
pub(crate) fn proc_children_supported() -> io::Result<bool> {
    support(fs::read("/proc/thread-self/children").map(drop), || {
        fs::read("/proc/thread-self/stat")?;
        fs::read_dir("/proc/self/task").map(drop)
    })
}
#[cfg(target_os = "linux")]
fn parse_stat_fields(stat: &str) -> Option<(char, u32, u64)> {
    let (head, tail) = stat.rsplit_once(')')?;
    head.split_once(" (")?.0.parse::<u32>().ok()?;
    let mut fields = tail.split_whitespace();
    let state = fields.next()?;
    if state.len() != 1 || !"RSDZTWtXxKPI".contains(state) {
        return None;
    }
    let session = fields.nth(2)?.parse().ok()?;
    Some((
        state.chars().next()?,
        session,
        fields.nth(15)?.parse().ok()?,
    ))
}
#[cfg(target_os = "linux")]
fn descriptors(pid: u32) -> impl Iterator<Item = fs::Metadata> {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .filter_map(|e| fs::metadata(e.ok()?.path()).ok())
}
#[cfg(target_os = "linux")]
pub(crate) fn held_fifos(pid: u32) -> HashSet<FileId> {
    descriptors(pid)
        .filter(|m| m.file_type().is_fifo())
        .map(|m| identity(&m))
        .collect()
}
#[cfg(target_os = "linux")]
fn stdin_kind(pid: u32) -> StdinKind {
    let Ok(m) = fs::metadata(format!("/proc/{pid}/fd/0")) else {
        return StdinKind::Other;
    };
    if m.file_type().is_fifo() {
        StdinKind::Fifo(identity(&m))
    } else if m.file_type().is_socket() {
        StdinKind::Socket(identity(&m))
    } else {
        StdinKind::Other
    }
}
#[cfg(target_os = "linux")]
fn gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH)
}
#[cfg(target_os = "linux")]
pub(crate) fn read_node(pid: u32, sender: Option<&SenderMatch>) -> NodeRead {
    use NodeRead::{Unreadable, Vanished};
    let stat = match read_process_stat(pid as libc::pid_t) {
        Ok(s) => s,
        Err(e) if gone(&e) => return Vanished,
        Err(_) => return Unreadable("stat"),
    };
    let Some((state, session, start)) = parse_stat_fields(&stat) else {
        return Unreadable("stat_parse");
    };
    let tasks = match fs::read_dir(format!("/proc/{pid}/task")) {
        Ok(t) => t,
        Err(e) if gone(&e) => return Vanished,
        Err(_) => return Unreadable("task_list"),
    };
    let mut children = vec![];
    let mut tids = vec![];
    for task in tasks {
        let task = match task {
            Ok(t) => t,
            Err(e) if gone(&e) => continue,
            Err(_) => return Unreadable("task_list"),
        };
        tids.push(task.file_name());
        let data = match fs::read_to_string(task.path().join("children")) {
            Ok(s) => s,
            Err(e) if gone(&e) => continue,
            Err(_) => return Unreadable("children"),
        };
        for child in data.split_whitespace() {
            let Ok(id) = child.parse::<u32>() else {
                return Unreadable("children_parse");
            };
            if id == 0 {
                return Unreadable("children_parse");
            }
            children.push(id);
        }
    }
    let link = PathBuf::from(format!("/proc/{pid}/exe"));
    let exe = fs::read_link(&link).ok().zip(executable(&link));
    let sender = sender.is_some_and(|m| {
        exe.as_ref().is_some_and(|(_, id)| *id == m.exe)
            && fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|b| is_sender_argv(&b, &m.token, &m.to))
    });
    let waiting = state == 'S'
        && tids.len() == 1
        && tids[0].to_str() == Some(&pid.to_string())
        && children.len() == 1
        && exe.as_ref().is_some_and(|(_, id)| {
            ["/bin/bash", "/bin/dash"]
                .iter()
                .any(|p| executable(Path::new(p)) == Some(*id))
        })
        && fs::read_to_string(format!("/proc/{pid}/wchan")).is_ok_and(|s| s == "do_wait");
    NodeRead::Node(ProcNode {
        state,
        session,
        start,
        stdin: stdin_kind(pid),
        sender,
        children,
        exe,
        waiting,
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn catalog(name: &str) -> Option<&'static str> {
    [
        "codebase-memory-mcp",
        "codebase-memory",
        "codex-code-mode-host",
    ]
    .into_iter()
    .find(|n| *n == name)
}
#[cfg(target_os = "linux")]
fn peer_reply(data: &[u8], inode: u32) -> Option<u32> {
    let word = |i| Some(u32::from_ne_bytes(data.get(i..i + 4)?.try_into().ok()?));
    if data.len() < 32
        || word(0)? as usize != data.len()
        || data[4..6] != 20u16.to_ne_bytes()
        || data[6..8] != [0, 0]
        || word(8)? != 1
        || data[16] != libc::AF_UNIX as u8
        || data[18] != 1
        || word(20)? != inode
    {
        return None;
    }
    let mut pos = 32;
    let mut peer = None;
    while pos < data.len() {
        let len = u16::from_ne_bytes(data.get(pos..pos + 2)?.try_into().ok()?) as usize;
        let kind = u16::from_ne_bytes(data.get(pos + 2..pos + 4)?.try_into().ok()?);
        if len < 4 || pos + len > data.len() {
            return None;
        }
        if kind == 2 {
            // UNIX_DIAG_PEER
            if len != 8 || peer.is_some() {
                return None;
            }
            peer = Some(word(pos + 4)?);
        }
        pos += len.next_multiple_of(4);
    }
    peer.filter(|p| pos == data.len() && *p != 0 && *p != inode)
}
/// No time limit: the kernel answers inside `sendto`, so the reply is already queued when it
/// returns. A limit could only discard a good answer, for example when that first call also had
/// to load the `unix_diag` module. `scan_settled` covers what changes during that wait.
#[cfg(target_os = "linux")]
fn socket_peer(inode: u32) -> Option<u32> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // SAFETY: constant socket parameters, no borrowed memory.
    let raw = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            libc::NETLINK_SOCK_DIAG,
        )
    };
    if raw < 0 {
        return None;
    }
    // SAFETY: successful socket returns a new, exclusively owned descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // nlmsghdr + unix_diag_req. One inode, UDIAG_SHOW_PEER, no cookie.
    let mut request = [0u8; 40];
    request[..4].copy_from_slice(&40u32.to_ne_bytes());
    request[4..6].copy_from_slice(&20u16.to_ne_bytes()); // SOCK_DIAG_BY_FAMILY
    request[6..8].copy_from_slice(&1u16.to_ne_bytes());
    request[8..12].copy_from_slice(&1u32.to_ne_bytes());
    request[16] = libc::AF_UNIX as u8;
    request[20..24].fill(255);
    request[24..28].copy_from_slice(&inode.to_ne_bytes());
    request[28..32].copy_from_slice(&4u32.to_ne_bytes());
    request[32..].fill(255);
    // SAFETY: zero initializes integer fields including kernel destination pid/groups.
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as _;
    let mut size = std::mem::size_of_val(&addr) as libc::socklen_t;
    // SAFETY: both input buffers live for the call with exact sizes.
    let sent = unsafe {
        libc::sendto(
            fd.as_raw_fd(),
            request.as_ptr().cast(),
            request.len(),
            0,
            std::ptr::from_ref(&addr).cast(),
            size,
        )
    };
    if sent != 40 {
        return None;
    }
    let mut data = [0u8; 4096];
    // SAFETY: writable buffers sized as supplied. MSG_TRUNC returns full datagram length.
    let n = unsafe {
        libc::recvfrom(
            fd.as_raw_fd(),
            data.as_mut_ptr().cast(),
            data.len(),
            libc::MSG_TRUNC,
            std::ptr::from_mut(&mut addr).cast(),
            &mut size,
        )
    };
    if size as usize != std::mem::size_of_val(&addr)
        || addr.nl_family != libc::AF_NETLINK as u16
        || addr.nl_pid != 0
        || addr.nl_groups != 0
        || i32::from(data[17]) != libc::SOCK_STREAM
    {
        return None;
    }
    peer_reply(data.get(..usize::try_from(n).ok()?)?, inode)
}
/// Whether the root still holds the other end of a socket. The other end of a connected stream
/// socket never changes, so it is looked up once; what the root holds is read every time.
#[cfg(target_os = "linux")]
pub(crate) fn root_peer(root: u32) -> impl Fn(FileId) -> bool {
    let peers = RefCell::new(HashMap::new());
    move |(dev, ino)| {
        let peer = *peers
            .borrow_mut()
            .entry(ino)
            .or_insert_with(|| u32::try_from(ino).ok().and_then(socket_peer));
        peer.is_some_and(|peer| {
            descriptors(root)
                .any(|m| m.file_type().is_socket() && identity(&m) == (dev, u64::from(peer)))
        })
    }
}

/// A peer lookup may take long, and meanwhile anything that excused a process may stop being true.
/// So, when a lookup was needed to find no work, applies every rule of `scan_tree` again to a new
/// reading. That second scan looks up nothing: a socket that the first one did not approve is work.
#[cfg(target_os = "linux")]
pub(crate) fn scan_settled(
    root: u32,
    root_fifos: &dyn Fn() -> HashSet<FileId>,
    limit: usize,
    approved: &dyn Fn(&ProcNode) -> bool,
    root_peer: &dyn Fn(FileId) -> bool,
    read: &mut dyn FnMut(u32) -> NodeRead,
) -> TreeScan {
    let attached = RefCell::new(HashSet::new());
    let look_up = |id| {
        let held = root_peer(id);
        if held {
            attached.borrow_mut().insert(id);
        }
        held
    };
    let scan = scan_tree(root, &root_fifos(), limit, approved, &look_up, read);
    let attached = attached.borrow();
    if scan.work > 0 || scan.uncertain.is_some() || attached.is_empty() {
        return scan;
    }
    let still = |id| attached.contains(&id) && root_peer(id);
    scan_tree(root, &root_fifos(), limit, approved, &still, read)
}

#[cfg(target_os = "linux")]
pub(crate) fn scan_tree(
    root: u32,
    root_fifos: &HashSet<FileId>,
    limit: usize,
    approved: &dyn Fn(&ProcNode) -> bool,
    root_peer: &dyn Fn(FileId) -> bool,
    read: &mut dyn FnMut(u32) -> NodeRead,
) -> TreeScan {
    let mut scan = TreeScan::default();
    let root_node = match read(root) {
        NodeRead::Vanished => return scan,
        NodeRead::Unreadable(r) => {
            return TreeScan {
                root_present: true,
                uncertain: Some(r),
                ..scan
            }
        }
        NodeRead::Node(n) => n,
    };
    scan.root_present = true;
    let mut seen = HashSet::from([root]);
    let mut queue = VecDeque::new();
    let mut live = HashMap::new();
    let mut order = vec![];
    for child in root_node.children {
        queue.push_back((child, root, 1));
    }
    while let Some((pid, parent, depth)) = queue.pop_front() {
        if !seen.insert(pid) {
            continue;
        }
        if seen.len() > limit {
            scan.uncertain = Some("tree_limit");
            break;
        }
        let node = match read(pid) {
            NodeRead::Vanished => continue,
            NodeRead::Unreadable(r) => {
                scan.uncertain = Some(r);
                continue;
            }
            NodeRead::Node(n) if matches!(n.state, 'Z' | 'X') => continue,
            NodeRead::Node(n) => n,
        };
        for &child in &node.children {
            queue.push_back((child, pid, depth + 1));
        }
        live.insert(pid, (parent, node));
        order.push((pid, depth));
    }
    for (pid, depth) in order.into_iter().rev() {
        let (_, node) = &live[&pid];
        if node.sender {
            continue;
        }
        if node.waiting
            && let [child] = node.children.as_slice()
            && live
                .get(child)
                .is_some_and(|(parent, n)| *parent == pid && n.sender)
            && let NodeRead::Node(after) = read(pid)
            && after.waiting
            && after.start == node.start
            && after.exe == node.exe
            && after.children == node.children
        {
            continue;
        }
        if depth == 1 && node.session == root_node.session && approved(node) {
            match node.stdin {
                StdinKind::Fifo(id) if root_fifos.contains(&id) => continue,
                StdinKind::Socket(id)
                    if root_peer(id)
                        && matches!(read(pid),NodeRead::Node(n)
 if n.stdin==node.stdin&&n.exe==node.exe&&n.start==node.start&&n.session==node.session) =>
                {
                    continue
                }
                _ => {}
            }
        }
        scan.work += 1;
        if scan.first.is_none_or(|(first, _, _)| pid < first) {
            let label = node
                .exe
                .as_ref()
                .and_then(|(p, _)| catalog(p.file_name()?.to_str()?));
            scan.first = Some((pid, node.start, label));
        }
    }
    scan
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
