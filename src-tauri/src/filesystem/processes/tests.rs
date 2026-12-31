use super::*;
use StdinKind::{Fifo, Other, Socket};

fn node(children: &[u32]) -> ProcNode {
    ProcNode {
        children: children.to_vec(),
        session: 10,
        state: 'S',
        waiting: false,
        start: 100,
        stdin: Other,
        sender: false,
        exe: None,
    }
}
fn sender() -> ProcNode {
    ProcNode {
        sender: true,
        session: 12,
        ..node(&[])
    }
}
fn wrapper(children: &[u32]) -> ProcNode {
    ProcNode {
        waiting: true,
        session: 11,
        ..node(children)
    }
}
fn pipe() -> ProcNode {
    ProcNode {
        stdin: Fifo((1, 5)),
        ..node(&[])
    }
}
fn scan(nodes: Vec<(u32, ProcNode)>, allow: bool, peer: bool, limit: usize) -> TreeScan {
    let mut map: HashMap<_, _> = nodes
        .into_iter()
        .map(|(id, n)| (id, NodeRead::Node(n)))
        .collect();
    scan_tree(
        10,
        &HashSet::from([(1, 5)]),
        limit,
        &|_| allow,
        &|_| peer,
        &mut |id| {
            if id == 99 {
                return NodeRead::Unreadable("stat");
            }
            map.get_mut(&id).cloned().unwrap_or(NodeRead::Vanished)
        },
    )
}
fn work(nodes: Vec<(u32, ProcNode)>) -> usize {
    let s = scan(nodes, true, true, 4096);
    assert_eq!(s.uncertain, None);
    s.work
}
#[test]
fn stat_fields() {
    let stat = format!("10 (sp ace)) S 1 2 10 {}123", "0 ".repeat(15));
    assert_eq!(parse_stat_fields(&stat), Some(('S', 10, 123)));
    for s in [
        "",
        "10 (foo) S 1 2 3",
        &stat.replace("123", "x"),
        &stat.replace("S", "SS"),
    ] {
        assert!(parse_stat_fields(s).is_none());
    }
}
#[test]
fn support_requires_positive_proc_evidence() {
    assert!(support(Ok(()), || panic!()).unwrap());
    let missing = || Err(io::Error::from_raw_os_error(libc::ENOENT));
    assert!(!support(missing(), || Ok(())).unwrap());
    assert!(support(missing(), missing).is_err());
    for e in [libc::EACCES, libc::EIO] {
        assert!(support(Err(io::Error::from_raw_os_error(e)), || Ok(())).is_err());
    }
}
#[test]
fn services_require_approval_and_peer() {
    for stdin in [Fifo((1, 5)), Socket((2, 7))] {
        let nodes = vec![(10, node(&[11])), (11, ProcNode { stdin, ..node(&[]) })];
        assert_eq!(scan(nodes.clone(), true, true, 10).work, 0);
        assert_eq!(scan(nodes.clone(), false, true, 10).work, 1);
        if matches!(stdin, Socket(_)) {
            assert_eq!(scan(nodes, true, false, 10).work, 1);
        }
    }
    assert!(socket_peer(7, Instant::now()).is_none());
    let mut reply = [0u8; 40];
    reply[..4].copy_from_slice(&40u32.to_ne_bytes());
    reply[4..6].copy_from_slice(&20u16.to_ne_bytes());
    reply[8..12].copy_from_slice(&1u32.to_ne_bytes());
    reply[16] = 1;
    reply[18] = 1;
    reply[20..24].copy_from_slice(&7u32.to_ne_bytes());
    reply[32..34].copy_from_slice(&8u16.to_ne_bytes());
    reply[34..36].copy_from_slice(&2u16.to_ne_bytes());
    reply[36..].copy_from_slice(&8u32.to_ne_bytes());
    assert_eq!(peer_reply(&reply, 7), Some(8));
    for i in [0, 4, 8, 16, 18, 20, 32, 34] {
        let mut bad = reply;
        bad[i] ^= 1;
        assert_eq!(peer_reply(&bad, 7), None);
    }
    for len in 0..40 {
        assert_eq!(peer_reply(&reply[..len], 7), None);
    }
}
#[test]
fn a_fifo_the_root_does_not_hold_is_work() {
    assert_eq!(
        work(vec![
            (10, node(&[11])),
            (
                11,
                ProcNode {
                    stdin: Fifo((1, 6)),
                    ..node(&[])
                }
            )
        ]),
        1
    );
}
#[test]
fn a_direct_child_on_the_terminal_or_dev_null_is_work() {
    let s = scan(
        vec![(10, node(&[11, 12])), (11, node(&[])), (12, node(&[]))],
        true,
        true,
        10,
    );
    assert_eq!(s.work, 2);
    assert_eq!(s.first, Some((11, 100, None)));
}
#[test]
fn another_session_is_work_whatever_its_stdin() {
    assert_eq!(
        work(vec![
            (10, node(&[11])),
            (
                11,
                ProcNode {
                    session: 11,
                    ..pipe()
                }
            )
        ]),
        1
    );
}
#[test]
fn a_piped_grandchild_in_the_session_is_work() {
    assert_eq!(
        work(vec![(10, node(&[11])), (11, node(&[21])), (21, pipe())]),
        2
    );
}
#[test]
fn work_under_a_helper_is_counted() {
    assert_eq!(
        work(vec![
            (10, node(&[11])),
            (
                11,
                ProcNode {
                    children: vec![21, 22],
                    ..pipe()
                }
            ),
            (
                21,
                ProcNode {
                    stdin: Socket((2, 7)),
                    ..node(&[])
                }
            ),
            (
                22,
                ProcNode {
                    session: 22,
                    ..node(&[])
                }
            )
        ]),
        2
    );
}
#[test]
fn a_sender_and_its_exclusive_wrappers_are_not_work() {
    assert_eq!(
        work(vec![
            (10, node(&[11, 12])),
            (11, wrapper(&[21])),
            (21, sender()),
            (12, sender())
        ]),
        0
    );
    assert_eq!(
        work(vec![(10, node(&[11])), (11, node(&[21])), (21, sender())]),
        1
    );
    let mut calls = 0;
    let s = scan_tree(10, &HashSet::new(), 10, &|_| false, &|_| false, &mut |id| {
        NodeRead::Node(match id {
            10 => node(&[11]),
            11 => {
                calls += 1;
                ProcNode {
                    start: calls,
                    ..wrapper(&[21])
                }
            }
            _ => sender(),
        })
    });
    assert_eq!(s.work, 1);
}
#[test]
fn a_wrapper_with_parallel_work_is_work() {
    assert_eq!(
        work(vec![
            (10, node(&[11])),
            (11, wrapper(&[21, 22])),
            (21, sender()),
            (22, node(&[]))
        ]),
        2
    );
}
#[test]
fn a_sender_child_is_work() {
    assert_eq!(
        work(vec![
            (10, node(&[11])),
            (
                11,
                ProcNode {
                    children: vec![21],
                    ..sender()
                }
            ),
            (21, node(&[]))
        ]),
        1
    );
}
#[test]
fn a_childless_wrapper_is_work() {
    assert_eq!(work(vec![(10, node(&[11])), (11, wrapper(&[]))]), 1);
}
#[test]
fn zombies_are_ignored() {
    let z = ProcNode {
        state: 'Z',
        ..node(&[21])
    };
    assert_eq!(
        work(vec![
            (10, node(&[11, 12])),
            (11, z.clone()),
            (
                12,
                ProcNode {
                    state: 'X',
                    ..node(&[])
                }
            ),
            (21, node(&[]))
        ]),
        0
    );
    assert_eq!(
        work(vec![(10, node(&[11])), (11, wrapper(&[21])), (21, z)]),
        1
    );
}
#[test]
fn a_vanished_descendant_is_skipped() {
    assert_eq!(work(vec![(10, node(&[11]))]), 0);
}
#[test]
fn an_unreadable_descendant_is_uncertain_and_work_still_counts() {
    let s = scan(vec![(10, node(&[99, 12])), (12, node(&[]))], true, true, 10);
    assert_eq!(s.work, 1);
    assert_eq!(s.uncertain, Some("stat"));
}
#[test]
fn root_vanished_is_not_present() {
    assert!(!scan(vec![], false, false, 10).root_present);
}
#[test]
fn root_unreadable_is_uncertain() {
    let s = scan_tree(10, &HashSet::new(), 10, &|_| false, &|_| false, &mut |_| {
        NodeRead::Unreadable("stat")
    });
    assert!(s.root_present);
    assert_eq!(s.uncertain, Some("stat"));
}
#[test]
fn the_tree_limit_is_uncertain() {
    let s = scan(
        (10..15).map(|id| (id, node(&[id + 1]))).collect(),
        true,
        true,
        3,
    );
    assert_eq!(s.uncertain, Some("tree_limit"));
}
#[test]
fn child_loops_and_duplicates_terminate() {
    assert_eq!(work(vec![(10, node(&[11, 11])), (11, node(&[10, 11]))]), 1);
}
#[test]
fn sender_argv_rule() {
    let check = |line: &str| is_sender_argv(line.replace(' ', "\0").as_bytes(), "T", "C");
    let good = "ac send --token T --to C --send f.md";
    assert!(check(good));
    assert!(check(
        "ac send --token=T --to=C --send=f --mode=wake --root=/a\0"
    ));
    for bad in [
        "ac get --token T --to C --send f",
        "ac send --token T --send f",
        "ac send --token T --to C --send",
        "ac send --token T --to C --send=../f",
        "ac send --token=T --to=C --send=",
        "ac send --token x --to C --send f",
        "ac send --token T --to x --send f",
    ] {
        assert!(!check(bad));
    }
    for suffix in [
        "--token T",
        "--to C",
        "--send f",
        "--mode other",
        "--mode wake --mode wake",
        "--command x",
        "--command=x",
        "--pty-input x",
        "--pty-input=x",
        "--pty-input-file x",
        "--get-output",
        "--get-output=true",
        "--root",
    ] {
        assert!(!check(&format!("{good} {suffix}")));
    }
    assert!(!is_sender_argv(
        b"ac\0send\0--token=T\0--to=C\0--send=\xff",
        "T",
        "C"
    ));
}
#[test]
fn read_node_of_self_reports_its_session() {
    assert!(
        proc_children_supported().expect("proc access"),
        "kernel lacks /proc children"
    );
    let NodeRead::Node(n) = read_node(std::process::id(), None) else {
        panic!()
    };
    // SAFETY: zero requests the calling process's session, no pointers.
    assert_eq!(n.session, unsafe { libc::getsid(0) } as u32);
    assert!(!n.sender);
}
