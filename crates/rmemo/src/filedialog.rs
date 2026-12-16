//! ファイルのダイアログ (開く、名前を付けて保存) の画面側。元の版の `tkui/filedialog.py` に当たる。
//!
//! 状態と決める規則は GUI に依存しない `memo_core::filedialog::FileDialog` が持つ。ここは、
//! 画面 (`ui/filedialog.slint`、MainWindow の `fd-*`) の操作をモデルに渡し、モデルの状態を画面に映し、
//! 決まったら (または取り消したら) 呼び出し元の callback を呼ぶ層。上書きの確認は、確認のダイアログ
//! (`Dialogs::choose` と同じ仕組み) を重ねて出す。
//!
//! キーは `ui/main.slint` の `capture-key-pressed` が受け、ESC と C-g は `fd-cancel`、Return は
//! `handle-return`、上下は `fd-move`、Ctrl+Tab (Shift 付きは逆) は `fd-cycle-tab` になる。ほかのダイアログ
//! (フォント、認証の入力) と同じで、キーの表 (`keymap`) には入れない。
//!
//! リモートのタブ (元の版の `_build_remote` / `list_dir` / `_accept_remote` / `_check_remote`) の通信は、
//! `App` のリモートの実行器 (`remote_start_with`) で行う。ダイアログは `FileReq::link` (`App` を後から
//! 動かす手がかり) を持ち、リモートに関わる操作 (リモートのタブの決定、一覧、タブの切り替え、閉じる)
//! を `Link` 経由で `App` に対して行う。`link` が無ければ (テストなど)、リモートのタブは使えない。
//! 取り消す (Esc、C-g、閉じる、決める) のは、このダイアログが始めた操作 (`Ctl::own`) だけ。
//! 認証の入力とホスト鍵の確認は、実行器が出すダイアログ (`SecretDialog`、`choose`) が上に重なり、
//! 閉じるとここへフォーカスが戻る (`SlintDialogs::refocus`)。

use std::cell::RefCell;
use std::rc::Rc;

use memo_core::filedialog::{
    CANCELLED_STATUS, FileDialog, Init, Kind, ListReq, Mode, OVERWRITE_BUTTONS, OVERWRITE_CANCEL,
    OVERWRITE_MESSAGE, Outcome, REMOTE_UNAVAILABLE, RemoteState,
};
use memo_core::location::{DocPath, RemoteLocation};
use memo_core::osdep::{Env, Os};
use memo_core::remote::fs::RemoteEntry;
use memo_core::remote::worker::{Job, JobCtx, JobResult, OpId};
use memo_core::remote::{self, RemoteError};
use memo_core::storage::PlaceTab;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

use crate::app::{App, Link};
use crate::dialogs::{Choice, ChoiceCb, FileCb, FileReq};
use crate::remote_ui::{Sink, unpack};
use crate::{FileRow, MainWindow};

/// 確認を出す関数 (`SlintDialogs` の `choose` と同じ。出す順は待たせる)。
pub type Confirm = Rc<dyn Fn(Choice, ChoiceCb)>;

/// このダイアログが始めたリモートの操作。
struct Own {
    op: OpId,
    /// 保存先の存在の確認 (一覧ではない)。
    check: bool,
}

struct Ctl {
    dlg: FileDialog,
    cb: Option<FileCb>,
    /// 一覧で選んでいる行。
    sel: Option<usize>,
    rows: Rc<VecModel<FileRow>>,
    drives: Rc<VecModel<SharedString>>,
    hosts: Rc<VecModel<SharedString>>,
    /// `App` を後から動かす手がかり (リモートの操作に使う)。
    link: Option<Link>,
    own: Option<Own>,
}

pub struct FileHost {
    ui: Weak<MainWindow>,
    cur: RefCell<Option<Ctl>>,
    confirm: Confirm,
    os: Os,
    env: Env,
}

/// 中身が違うときだけ `model` を置き換える。置き換えると行の部品が作り直され、クリックの途中の状態
/// (ダブルクリックの 1 回目) が消えるので、変わらない一覧は触らない。
fn set_if_changed<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    let same = model.row_count() == new.len()
        && new
            .iter()
            .enumerate()
            .all(|(i, s)| model.row_data(i).as_ref() == Some(s));
    if !same {
        model.set_vec(new);
    }
}

fn strings(v: &[&str]) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = v.iter().map(|s| (*s).into()).collect();
    ModelRc::from(Rc::new(VecModel::from(items)))
}

impl FileHost {
    /// `ui` の `fd-*` の操作を受けるように結ぶ。
    pub fn new(ui: &MainWindow, confirm: Confirm, os: Os, env: Env) -> Rc<FileHost> {
        let host = Rc::new(FileHost {
            ui: ui.as_weak(),
            cur: RefCell::new(None),
            confirm,
            os,
            env,
        });
        ui.set_fd_types(strings(&Kind::LABELS));
        macro_rules! wire {
            ($on:ident, |$h:ident $(, $a:ident)*| $body:expr) => {{
                let h = host.clone();
                ui.$on(move |$($a),*| {
                    let $h = &h;
                    $body
                });
            }};
        }
        wire!(on_fd_tab_clicked, |h, i| h.tab_clicked(i));
        wire!(on_fd_cycle_tab, |h, back| h.cycle_tab(back));
        wire!(on_fd_drive_selected, |h, v| h.drive_selected(&v));
        wire!(on_fd_go, |h| h.go());
        wire!(on_fd_row_clicked, |h, i| h.row_clicked(i));
        wire!(on_fd_row_activated, |h, i| h.row_activated(i));
        wire!(on_fd_name_edited, |h| h.name_edited());
        wire!(on_fd_dir_edited, |h| h.dir_edited());
        wire!(on_fd_host_edited, |h| h.host_edited());
        wire!(on_fd_connect, |h| h.connect());
        wire!(on_fd_host_picked, |h, v| h.host_picked(&v));
        wire!(on_fd_type_selected, |h, v| h.type_selected(&v));
        wire!(on_fd_accept, |h| h.accept());
        wire!(on_fd_cancel, |h| h.cancel());
        wire!(on_fd_close, |h| h.close_dialog());
        wire!(on_fd_move, |h, d| h.move_sel(d));
        host
    }

    /// ダイアログを開く。すでに開いている、または窓が無いときは取り消しとして `cb` を呼ぶ。
    pub fn open(self: &Rc<Self>, mode: Mode, req: FileReq, cb: FileCb) {
        let Some(ui) = self.ui.upgrade() else {
            return cb(None, None);
        };
        if self.cur.borrow().is_some() {
            return cb(None, None);
        }
        let mut dlg = FileDialog::new(
            mode,
            self.os,
            self.env.clone(),
            req.last.as_ref(),
            Init {
                name: req.name,
                start_tab: req.start_tab,
                start_dir: req.start_dir,
                start_remote: req.start_remote,
            },
        );
        dlg.set_hosts(req.hosts);
        let ctl = Ctl {
            dlg,
            cb: Some(cb),
            sel: None,
            rows: Rc::default(),
            drives: Rc::default(),
            hosts: Rc::default(),
            link: req.link,
            own: None,
        };
        ui.set_fd_rows(ModelRc::from(ctl.rows.clone()));
        ui.set_fd_drives(ModelRc::from(ctl.drives.clone()));
        ui.set_fd_hosts(ModelRc::from(ctl.hosts.clone()));
        ui.set_fd_title(
            if mode == Mode::Open {
                "開く"
            } else {
                "名前を付けて保存"
            }
            .into(),
        );
        ui.set_fd_action(
            if mode == Mode::Open {
                "開く"
            } else {
                "保存"
            }
            .into(),
        );
        *self.cur.borrow_mut() = Some(ctl);
        self.sync(true);
        ui.set_fd_visible(true);
        ui.invoke_fd_focus();
        // 開いたときにリモートのタブなら、覚えている接続先の一覧を取る
        let remote = self.with(|c| {
            c.dlg.mark_visible();
            c.dlg.tab() == PlaceTab::Remote
        });
        if remote == Some(true) {
            self.after_tab_change();
        }
    }

    /// モデルの状態を画面に映す。`reset_sel` なら一覧の選択を外す。
    fn sync(&self, reset_sel: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let mut cur = self.cur.borrow_mut();
        let Some(c) = cur.as_mut() else { return };
        if reset_sel {
            c.sel = None;
        }
        let d = &c.dlg;
        ui.set_fd_tab(i32::from(d.tab() == PlaceTab::Remote));
        ui.set_fd_drive_visible(d.drive_visible() && d.tab() == PlaceTab::Local);
        set_if_changed(
            &c.drives,
            d.drives()
                .iter()
                .map(|s| s.as_str().into())
                .collect::<Vec<SharedString>>(),
        );
        let di = d
            .drives()
            .iter()
            .position(|x| x.eq_ignore_ascii_case(d.drive()));
        ui.set_fd_drive_index(di.map_or(-1, |i| i as i32));
        ui.set_fd_dir(d.dir_text().into());
        ui.set_fd_host(d.host_text().into());
        set_if_changed(
            &c.hosts,
            d.hosts()
                .iter()
                .map(|s| s.as_str().into())
                .collect::<Vec<SharedString>>(),
        );
        set_if_changed(
            &c.rows,
            d.display_rows()
                .iter()
                .zip(d.shown())
                .map(|(s, (_, is_dir))| FileRow {
                    text: s.as_str().into(),
                    is_dir: *is_dir,
                })
                .collect::<Vec<FileRow>>(),
        );
        ui.set_fd_sel(c.sel.map_or(-1, |i| i as i32));
        ui.set_fd_name(d.name().into());
        ui.set_fd_type_visible(d.type_visible());
        ui.set_fd_type_index(i32::from(d.kind() == Kind::All));
        ui.set_fd_status(d.status().into());
    }

    fn with<R>(&self, f: impl FnOnce(&mut Ctl) -> R) -> Option<R> {
        self.cur.borrow_mut().as_mut().map(f)
    }

    /// 状態の表示だけを画面に映す (進捗。入力中の欄は触らない)。
    fn sync_status(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(st) = self.with(|c| c.dlg.status().to_string()) {
            ui.set_fd_status(st.into());
        }
    }

    /// `App` を借りて `f` を行う。`App` に結ばれていれば `Link` 経由 (借りられなければ、借りられるまで待つ)、
    /// 結ばれていなければその場で `None` を渡して行う。
    fn with_app(self: &Rc<Self>, f: impl FnOnce(&Rc<FileHost>, Option<&mut App>) + 'static) {
        let link = self.with(|c| c.link.clone()).flatten();
        match link {
            Some(link) => {
                let h = self.clone();
                link.post(Box::new(move |a| f(&h, Some(a))));
            }
            None => f(self, None),
        }
    }

    /// 画面のファイル名、場所、接続先の欄の値をモデルに渡す (決める前、移動の前)。
    fn pull_fields(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let name = ui.get_fd_name().to_string();
        let dir = ui.get_fd_dir().to_string();
        let host = ui.get_fd_host().to_string();
        self.with(|c| {
            c.dlg.set_name(&name);
            c.dlg.set_dir_text(&dir);
            c.dlg.set_host_text(&host);
        });
    }

    fn focus_name(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.invoke_fd_focus();
        }
    }

    fn tab_clicked(self: &Rc<Self>, i: i32) {
        self.pull_fields();
        let tab = if i == 1 {
            PlaceTab::Remote
        } else {
            PlaceTab::Local
        };
        let changed = self.with(|c| c.dlg.select_tab(tab));
        self.sync(false);
        if changed == Some(true) {
            self.after_tab_change();
        }
    }

    fn cycle_tab(self: &Rc<Self>, back: bool) {
        self.pull_fields();
        let changed = self.with(|c| c.dlg.cycle_tab(back));
        self.sync(false);
        if changed == Some(true) {
            self.after_tab_change();
        }
    }

    /// リモートのタブを表示したとき。表示した後の初めの 1 回だけ、接続先を覚えていれば一覧を取る
    /// (始められなければ、次に表示したときにもう一度試す。ローカルのタブのまま閉じれば接続しない)。
    fn after_tab_change(self: &Rc<Self>) {
        self.with_app(|h, a| {
            if h.with(|c| c.dlg.want_auto_list()) != Some(true) {
                return;
            }
            let started = h.list_remote(a, None, false);
            h.with(|c| c.dlg.auto_list_started(started));
            h.sync_status();
        });
    }

    fn drive_selected(&self, v: &str) {
        self.with(|c| c.dlg.set_drive(v));
        self.sync(true);
    }

    /// 「移動」と、場所の欄の Return。
    fn go(self: &Rc<Self>) {
        self.pull_fields();
        if self.with(|c| c.dlg.tab()) == Some(PlaceTab::Remote) {
            self.with_app(|h, a| {
                h.list_remote(a, None, false);
                h.sync(false);
            });
        } else {
            self.with(|c| c.dlg.list_local(None));
            self.sync(true);
        }
    }

    /// 「接続」と、接続先の欄の Return: ホームを開く。
    fn connect(self: &Rc<Self>) {
        self.pull_fields();
        self.with_app(|h, a| {
            h.list_remote(a, None, true);
            h.sync(false);
        });
    }

    /// 候補から接続先を選んだ。
    fn host_picked(self: &Rc<Self>, v: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_fd_host(v.into());
        }
        self.connect();
    }

    fn name_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let name = ui.get_fd_name().to_string();
        self.with(|c| c.dlg.set_name(&name));
    }

    fn dir_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let dir = ui.get_fd_dir().to_string();
        self.with(|c| c.dlg.set_dir_text(&dir));
    }

    fn host_edited(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let host = ui.get_fd_host().to_string();
        self.with(|c| c.dlg.set_host_text(&host));
    }

    fn type_selected(&self, label: &str) {
        let Some(kind) = Kind::from_label(label) else {
            return;
        };
        self.pull_fields();
        self.with(|c| c.dlg.set_type(kind));
        self.sync(true);
    }

    fn row_clicked(&self, i: i32) {
        let i = i.max(0) as usize;
        self.with(|c| {
            c.dlg.select(i);
            c.sel = Some(i);
        });
        self.sync(false);
    }

    /// 上下キー。選んでいなければ、下は先頭、上は末尾から。
    fn move_sel(&self, delta: i32) {
        self.with(|c| {
            let n = c.dlg.shown().len() as i32;
            if n == 0 {
                return;
            }
            let next = match c.sel {
                Some(i) => (i as i32 + delta).clamp(0, n - 1),
                None if delta > 0 => 0,
                None => n - 1,
            } as usize;
            c.dlg.select(next);
            c.sel = Some(next);
        });
        self.sync(false);
        if let Some(ui) = self.ui.upgrade() {
            ui.invoke_fd_reveal();
        }
    }

    fn row_activated(self: &Rc<Self>, i: i32) {
        self.pull_fields();
        self.with_app(move |h, mut a| {
            h.push_state(a.as_deref_mut());
            let o = h.with(|c| c.dlg.activate(i.max(0) as usize));
            h.process(a, o);
        });
    }

    fn accept(self: &Rc<Self>) {
        self.pull_fields();
        self.with_app(|h, mut a| {
            h.push_state(a.as_deref_mut());
            let o = h.with(|c| c.dlg.accept());
            h.process(a, o);
        });
    }

    /// 決めた結果を処理する。
    fn process(self: &Rc<Self>, mut a: Option<&mut App>, o: Option<Outcome>) {
        let Some(o) = o else { return };
        // 決めるために、このダイアログが始めた一覧などを取り消す (続く操作を始められるように)
        if self.with(|c| c.dlg.take_drop_own()) == Some(true) {
            self.drop_own(a.as_deref_mut());
        }
        match o {
            Outcome::Stay => self.sync(true),
            Outcome::Done(p) => self.close(a, Some(p)),
            Outcome::Confirm(path) => {
                self.sync(false);
                let host = self.clone();
                let detail = path.to_string_lossy().into_owned();
                self.ask_overwrite(
                    detail,
                    Box::new(move |yes| {
                        if yes {
                            host.with_app(move |h, a| {
                                let o = h.with(|c| c.dlg.finish_local(&path));
                                h.process(a, o);
                            });
                        } else {
                            host.focus_name(); // 確認を閉じるとフォーカスが本文に戻る
                        }
                    }),
                );
            }
            Outcome::ConfirmRemote(loc) => {
                self.sync(false);
                let host = self.clone();
                self.ask_overwrite(
                    loc.display_full(),
                    Box::new(move |yes| {
                        if yes {
                            host.with_app(move |h, a| {
                                let o = h.with(|c| c.dlg.finish_remote(&loc));
                                h.process(a, o);
                            });
                        } else {
                            host.focus_name();
                        }
                    }),
                );
            }
            Outcome::List(path) => {
                self.push_state(a.as_deref_mut());
                self.list_remote(a, Some(&path), false);
                self.sync(false);
            }
            Outcome::Check(loc) => {
                self.push_state(a.as_deref_mut());
                self.check_remote(a, loc);
                self.sync(false);
            }
        }
    }

    /// 上書きの確認 (`yes` は「上書き」が押されたか)。
    fn ask_overwrite(&self, detail: String, k: Box<dyn FnOnce(bool)>) {
        let choice = Choice {
            message: OVERWRITE_MESSAGE.to_string(),
            detail,
            buttons: OVERWRITE_BUTTONS.iter().map(|s| s.to_string()).collect(),
            cancel: OVERWRITE_CANCEL,
        };
        let cb: ChoiceCb = Box::new(move |i| k(i == 0));
        (self.confirm)(choice, cb);
    }

    /// Esc と C-g。このダイアログが始めた操作 (接続、一覧、存在の確認) が動いていれば、その操作だけを
    /// 取り消して開いたままにする (元の版は取り消して閉じる。意図した違い)。動いていなければ閉じる。
    pub fn cancel(self: &Rc<Self>) {
        self.pull_fields();
        self.with_app(|h, mut a| {
            h.push_state(a.as_deref_mut());
            if h.with(|c| c.own.is_some()) == Some(true) {
                h.drop_own(a);
                h.sync_status();
                h.focus_name();
                return;
            }
            h.close(a, None);
        });
    }

    /// 「キャンセル」のボタン: 動いている操作があれば取り消して、閉じる。
    pub fn close_dialog(self: &Rc<Self>) {
        self.pull_fields();
        self.with_app(|h, a| h.close(a, None));
    }

    /// 閉じる (決定も取り消しも)。このダイアログが始めた操作が動いていれば取り消し、最後の状態を
    /// `cb` に渡す (呼び出し側が保存する)。
    fn close(&self, a: Option<&mut App>, result: Option<DocPath>) {
        // `cur` を外してから操作を取り消す (取り消しの続き `on_cancel` は、閉じた後なので何もしない)
        let Some(mut c) = self.cur.borrow_mut().take() else {
            return;
        };
        // 決定して閉じるとき、このダイアログが始めた操作 (一覧、存在の確認) がまだ動いていれば取り消す。
        // 残すと、続く open_location / save_tab が「実行中」で失敗し、閉じた後に認証を尋ねることもある
        if let (Some(own), Some(a)) = (c.own.take(), a)
            && a.remote.current_op() == Some(own.op)
        {
            a.remote_cancel();
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_fd_visible(false);
            ui.invoke_focus_editor();
        }
        let last = c.dlg.last_place();
        if let Some(cb) = c.cb.take() {
            cb(result, Some(last));
        }
    }

    // ---- リモートの操作 ----

    /// リモートの操作の実行の状態をモデルに知らせる (モデルの決める規則が見る)。
    fn push_state(&self, a: Option<&mut App>) {
        let (busy, cur) = match a {
            Some(a) => (a.remote_busy(), a.remote.current_op()),
            None => (false, None),
        };
        self.with(|c| {
            if c.own.as_ref().is_some_and(|o| Some(o.op) != cur) {
                c.own = None; // 終わった (または取り消された)
            }
            c.dlg.set_remote_state(RemoteState {
                busy,
                own_running: c.own.is_some(),
                own_is_check: c.own.as_ref().is_some_and(|o| o.check),
            });
        });
    }

    /// このダイアログが始めた操作が動いていれば取り消す (ほかの操作は取り消さない)。
    fn drop_own(&self, a: Option<&mut App>) {
        let own = self.with(|c| c.own.take()).flatten();
        if let (Some(own), Some(a)) = (own, a)
            && a.remote.current_op() == Some(own.op)
        {
            a.remote_cancel();
        }
    }

    /// 進捗の出し先 (ダイアログの状態の表示)。
    fn sink(self: &Rc<Self>) -> Sink {
        let h = self.clone();
        Rc::new(move |text: &str| {
            h.with(|c| c.dlg.set_remote_status(text));
            h.sync_status();
        })
    }

    /// 取り消されたときの表示 (閉じた後なら何もしない)。
    fn on_cancelled(&self) {
        self.with(|c| {
            c.dlg.set_remote_status(CANCELLED_STATUS);
            c.own = None;
        });
        self.sync_status();
    }

    /// 始めた操作を、このダイアログのものとして覚える。
    fn remember_own(&self, a: &App, check: bool) {
        let op = a.remote.current_op();
        self.with(|c| c.own = op.map(|op| Own { op, check }));
    }

    /// `path` (None なら「場所」の欄) の一覧を、ワーカーで取る。始められなければ false (理由は状態の表示)。
    fn list_remote(self: &Rc<Self>, a: Option<&mut App>, path: Option<&str>, home: bool) -> bool {
        let Some(a) = a else {
            self.with(|c| c.dlg.set_remote_status(REMOTE_UNAVAILABLE));
            return false;
        };
        self.push_state(Some(&mut *a));
        let Some(req) = self
            .with(|c| c.dlg.remote_list_request(path, home))
            .flatten()
        else {
            return false;
        };
        let base = req.base.clone();
        let want = req.want.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", base.host));
            c.manager.connect(&base).await?;
            let d = match want {
                Some(d) => d,
                None => remote::fs::home(&c.manager, &base).await?,
            };
            c.progress
                .say(format!("{}: 一覧を取得しています...", base.host));
            let loc = RemoteLocation::new(base.user.clone(), base.host.clone(), base.port, &d)
                .map_err(|e| RemoteError::Other(e.0))?;
            let entries = remote::fs::listdir(&c.manager, &loc).await?;
            Ok::<_, RemoteError>((loc.path, entries))
        });
        let label = format!("{} に接続しています...", req.base.host);
        let loc = req.base.clone();
        let (h1, h2) = (self.clone(), self.clone());
        let started = a.remote_start_with(
            &label,
            Some(loc),
            job,
            Box::new(move |a, r| h1.listed(a, req, r)),
            Some(Box::new(move |_a| h2.on_cancelled())),
            Some(self.sink()),
        );
        if started {
            self.remember_own(a, false);
        }
        started
    }

    fn listed(self: &Rc<Self>, _a: &mut App, req: ListReq, r: JobResult) {
        if self.cur.borrow().is_none() {
            return; // 閉じた後
        }
        self.focus_name();
        let res = unpack::<(String, Vec<RemoteEntry>)>(r)
            .map(|(cwd, es)| (cwd, es.into_iter().map(|e| (e.name, e.is_dir)).collect()))
            .map_err(|e| e.text);
        let ok = res.is_ok();
        self.with(|c| {
            c.own = None;
            c.dlg.remote_listed(&req, res);
            if ok {
                c.sel = None;
            }
        });
        self.sync(ok);
    }

    /// 保存の対象がサーバーにあるかを、ワーカーで調べる。結果は `checked` が処理する。
    fn check_remote(self: &Rc<Self>, a: Option<&mut App>, loc: RemoteLocation) {
        let Some(a) = a else {
            self.with(|c| c.dlg.set_remote_status(REMOTE_UNAVAILABLE));
            return;
        };
        self.push_state(Some(&mut *a));
        if self.with(|c| c.dlg.remote_check_begin()) != Some(true) {
            return;
        }
        let l2 = loc.clone();
        let job = Job::new(move |c: JobCtx| async move {
            c.progress.say(format!("{} に接続しています...", l2.host));
            c.manager.connect(&l2).await?;
            c.progress
                .say(format!("{}: {} を調べています...", l2.host, l2.path));
            match remote::fs::stat(&c.manager, &l2).await {
                Ok(st) => Ok(Some(st.is_dir)),
                Err(RemoteError::NotFound(_)) => Ok(None),
                Err(e) => Err(e),
            }
        });
        let label = format!("{} に接続しています...", loc.host);
        let start_loc = loc.clone();
        let (h1, h2) = (self.clone(), self.clone());
        let started = a.remote_start_with(
            &label,
            Some(start_loc),
            job,
            Box::new(move |a, r| h1.checked(a, loc, r)),
            Some(Box::new(move |_a| h2.on_cancelled())),
            Some(self.sink()),
        );
        if started {
            self.remember_own(a, true);
        }
    }

    fn checked(self: &Rc<Self>, a: &mut App, loc: RemoteLocation, r: JobResult) {
        if self.cur.borrow().is_none() {
            return;
        }
        self.focus_name();
        let res = unpack::<Option<bool>>(r).map_err(|e| e.text);
        let o = self.with(|c| {
            c.own = None;
            c.dlg.remote_checked(&loc, res)
        });
        self.process(Some(a), o);
    }
}
