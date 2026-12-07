//! 速さの測定 (S17)。通常のテストでは実行しない。
//! `cargo test --release -p rmemo -- --ignored --nocapture perf_`

use std::time::{Duration, Instant};

use memo_core::textio::{self, Newline, TextEncoding};
use slint::platform::{Key, WindowEvent};

use crate::tests::{Fixture, setup};

const LINE: &str = "The quick brown fox jumps over the lazy dog. 日本語の文章も混ぜておきます。\n";
const HEADER: &str = "| 操作 | 条件 | 中央値 ms | 最大 ms |\n|---|---|---|---|";

fn make_text(bytes: usize) -> String {
    LINE.repeat(bytes / LINE.len())
}

fn named(k: Key) -> String {
    char::from(k).to_string()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn report(name: &str, cond: &str, mut v: Vec<Duration>) {
    v.sort();
    println!(
        "| {name} | {cond} | {:.3} | {:.3} |",
        ms(v[v.len() / 2]),
        ms(*v.last().unwrap())
    );
}

/// `n` 回の `op` の中央値と最大 (ミリ秒) を表示する。
fn bench(name: &str, cond: &str, n: usize, mut op: impl FnMut()) {
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        op();
        v.push(t.elapsed());
    }
    report(name, cond, v);
}

fn go(f: &Fixture, pos: usize) {
    f.app.borrow_mut().tab_mut().ed.set_cursor(pos);
    f.app.borrow_mut().refresh(true);
}

impl Fixture {
    fn qr_perf(&self, needle: &str, repl: &str) {
        let c: slint::SharedString = char::from(Key::Control).to_string().into();
        let m: slint::SharedString = char::from(Key::Alt).to_string().into();
        self.dispatch(WindowEvent::KeyPressed { text: c.clone() });
        self.dispatch(WindowEvent::KeyPressed { text: m.clone() });
        self.key("r");
        self.dispatch(WindowEvent::KeyReleased { text: m });
        self.dispatch(WindowEvent::KeyReleased { text: c });
        self.type_str(needle);
        self.key("\n");
        self.type_str(repl);
        self.key("\n");
    }
}

#[test]
#[ignore]
fn perf_open_and_keys() {
    let dir = tempfile::tempdir().unwrap();
    for (label, size) in [("1MB", 1_000_000), ("10MB", 10_000_000)] {
        let text = make_text(size);
        let p = dir.path().join(format!("{label}.txt"));
        std::fs::write(&p, &text).unwrap();
        let f = setup();
        let t = Instant::now();
        f.app.borrow_mut().open_path(&p);
        f.app.borrow_mut().refresh(true);
        println!(
            "open {label} UTF-8 (read+decode+first render): {:.1} ms",
            ms(t.elapsed())
        );
        if label == "10MB" {
            let q = dir.path().join("10MB-cp932.txt");
            textio::write_text(&q, &text, Newline::Lf, false, TextEncoding::Cp932).unwrap();
            let f2 = setup();
            let t = Instant::now();
            f2.app.borrow_mut().open_path(&q);
            f2.app.borrow_mut().refresh(true);
            println!("open 10MB CP932: {:.1} ms", ms(t.elapsed()));
        }
        println!("== キー入力 ({label})\n{HEADER}");
        let len = f.app.borrow().ed().rope().len_chars();
        for wrap in [false, true] {
            f.app.borrow_mut().set_wrap(wrap);
            let w = if wrap { "折返し有" } else { "折返し無" };
            for (pn, pos) in [("先頭", 0), ("中間", len / 2), ("末尾", len)] {
                let c = format!("{label} {w} {pn}");
                go(&f, pos);
                bench("入力 a", &c, 100, || f.key("a"));
                bench("Backspace", &c, 100, || f.key(&named(Key::Backspace)));
                bench("Return", &c, 100, || f.key(&named(Key::Return)));
                bench("Backspace (改行を消す)", &c, 100, || {
                    f.key(&named(Key::Backspace))
                });
                go(&f, pos);
                bench("C-n", &c, 100, || f.ctrl("n"));
                bench("C-p", &c, 100, || f.ctrl("p"));
                bench("C-v", &c, 50, || f.ctrl("v"));
                bench("M-v", &c, 50, || f.alt("v"));
            }
            bench("M->", &format!("{label} {w}"), 5, || f.alt(">"));
            bench("M-<", &format!("{label} {w}"), 5, || f.alt("<"));
        }
    }
}

#[test]
#[ignore]
fn perf_search_save() {
    let dir = tempfile::tempdir().unwrap();
    let text = make_text(10_000_000);
    let p = dir.path().join("10MB.txt");
    std::fs::write(&p, &text).unwrap();
    let f = setup();
    f.app.borrow_mut().open_path(&p);
    f.app.borrow_mut().refresh(true);
    println!("{HEADER}");
    for (name, q) in [
        ("isearch ASCII 5 文字 (一致)", "quick"),
        ("isearch 日本語 5 文字 (一致)", "日本語の文"),
        ("isearch ASCII 5 文字 (不一致)", "qzxjv"),
        ("isearch 日本語 5 文字 (不一致)", "日本語ぬね"),
        ("isearch 大文字あり (一致)", "Quick"),
    ] {
        f.alt("<");
        f.ctrl("s");
        let mut v = Vec::new();
        for c in q.chars() {
            let t = Instant::now();
            f.key(&c.to_string());
            v.push(t.elapsed());
        }
        report(name, "1 キーごと", v);
        bench("C-s 繰り返し", name, 20, || f.ctrl("s"));
        bench("C-r 繰り返し", name, 20, || f.ctrl("r"));
        f.ctrl("g");
    }
    // 置換
    f.alt("<");
    let n = text.matches("lazy").count();
    f.qr_perf("lazy", "!");
    let t = Instant::now();
    f.key("!");
    println!("query-replace ! ({n} 件, 10MB): {:.1} ms", ms(t.elapsed()));
    let t = Instant::now();
    f.ctrl("/");
    f.app.borrow_mut().refresh(true);
    println!("その undo: {:.1} ms", ms(t.elapsed()));
    // 保存
    f.key("a");
    let t = Instant::now();
    f.app.borrow_mut().cmd_save();
    println!(
        "C-x C-s 保存 10MB: {:.1} ms (modified={})",
        ms(t.elapsed()),
        f.app.borrow().ed().modified()
    );
    // 自動保存 (無名タブ)
    let g = setup();
    g.app.borrow_mut().tab_mut().ed.load(&text);
    g.app.borrow_mut().refresh(true);
    let t = Instant::now();
    g.app.borrow_mut().autosave_now(0);
    println!("自動保存 (無名 10MB, 作成+書込): {:.1} ms", ms(t.elapsed()));
    let t = Instant::now();
    g.app.borrow_mut().autosave_now(0);
    println!("自動保存 (2 回目): {:.1} ms", ms(t.elapsed()));
}

#[test]
#[ignore]
fn perf_long_line() {
    let f = setup();
    let long = "あいうえお ".repeat(200_000);
    let t = Instant::now();
    f.app.borrow_mut().tab_mut().ed.load(&long);
    f.app.borrow_mut().refresh(true);
    println!(
        "1 行 {} 字を読み込んで描画: {:.1} ms",
        long.chars().count(),
        ms(t.elapsed())
    );
    println!("{HEADER}");
    let len = f.app.borrow().ed().rope().len_chars();
    for wrap in [true, false] {
        f.app.borrow_mut().set_wrap(wrap);
        let w = if wrap { "折返し有" } else { "折返し無" };
        for (pn, pos) in [("先頭", 0), ("中間", len / 2), ("末尾", len)] {
            let c = format!("1 行 120 万字 {w} {pn}");
            go(&f, pos);
            bench("入力 a", &c, 20, || f.key("a"));
            bench("Backspace", &c, 20, || f.key(&named(Key::Backspace)));
            bench("C-f", &c, 20, || f.ctrl("f"));
        }
    }
}

/// リモートの読み込みと保存 (issue #2 の S16)。testkit のサーバー (ループバック) を相手に、20 MB 弱で測る。
#[test]
#[ignore]
fn perf_remote_read_save() {
    use memo_core::location::RemoteLocation;
    use memo_core::remote::testkit::SftpEnv;
    use memo_core::remote::worker::{Job, JobCtx, RemoteWorker, WorkerEvent};
    use memo_core::remote::{self, RemoteOptions};

    let env = SftpEnv::new();
    env.trust();
    let mut o = RemoteOptions::new(
        memo_core::osdep::Os::current(),
        env.env().with("USER", "user"),
    );
    o.use_agent = false;
    let mut w = RemoteWorker::spawn(o, None, None);
    let loc = RemoteLocation::new(
        Some("user".into()),
        "127.0.0.1",
        Some(env.port()),
        "/home/user/big.txt",
    )
    .unwrap();
    // 20 MB の上限より少し小さく
    let text = make_text(19 * 1024 * 1024);
    let bytes = text.len();
    std::fs::write(env.local_path("/home/user/big.txt"), &text).unwrap();

    let mut run = |job: Job| -> Duration {
        let t = Instant::now();
        w.start("perf", Some(loc.clone()), job).unwrap();
        loop {
            match w.recv_timeout(Duration::from_secs(120)) {
                Some(WorkerEvent::Done { result, .. }) => {
                    let out = result.expect("job");
                    let r = out
                        .downcast::<Result<(), memo_core::remote::RemoteError>>()
                        .expect("type");
                    r.expect("remote");
                    return t.elapsed();
                }
                Some(_) => continue,
                None => panic!("時間切れ"),
            }
        }
    };
    // 接続を先に張っておく (接続の時間は測らない)
    let l = loc.clone();
    run(Job::new(move |c: JobCtx| async move {
        remote::fs::disk_stamp(&c.manager, &l).await.map(|_| ())
    }));

    println!("{HEADER}");
    let mut reads = Vec::new();
    let mut saves = Vec::new();
    for _ in 0..5 {
        let l = loc.clone();
        reads.push(run(Job::new(move |c: JobCtx| async move {
            remote::fs::read_with_stamp(&c.manager, &l)
                .await
                .map(|(d, _)| {
                    assert!(!d.text.is_empty());
                })
        })));
        let l = loc.clone();
        let t2 = text.clone();
        saves.push(run(Job::new(move |c: JobCtx| async move {
            remote::fs::write_document_with_stamp(
                &c.manager,
                &l,
                &t2,
                Newline::Lf,
                false,
                TextEncoding::Utf8,
            )
            .await
            .map(|_| ())
        })));
    }
    let cond = format!("{:.1} MB、ループバック", bytes as f64 / 1048576.0);
    report("リモートの読み込み", &cond, reads);
    report("リモートの保存", &cond, saves);
}
