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
//! S13b で足すもの: リモートのタブの部品 (接続先、接続、場所、一覧)、リモートの操作の取り消し
//! (`cancel` が始めた操作だけを取り消す)、リモートの決定 (`Outcome::Done(DocPath::Remote)`)。

use std::cell::RefCell;
use std::rc::Rc;

use memo_core::filedialog::{
    FileDialog, Init, Kind, Mode, OVERWRITE_BUTTONS, OVERWRITE_CANCEL, OVERWRITE_MESSAGE, Outcome,
    REMOTE_PENDING,
};
use memo_core::location::DocPath;
use memo_core::osdep::{Env, Os};
use memo_core::storage::PlaceTab;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::MainWindow;
use crate::dialogs::{Choice, ChoiceCb, FileCb, FileReq};

/// 確認を出す関数 (`SlintDialogs` の `choose` と同じ。出す順は待たせる)。
pub type Confirm = Rc<dyn Fn(Choice, ChoiceCb)>;

struct Ctl {
    dlg: FileDialog,
    cb: Option<FileCb>,
    /// 一覧で選んでいる行。
    sel: Option<usize>,
    rows: Rc<VecModel<SharedString>>,
    drives: Rc<VecModel<SharedString>>,
}

pub struct FileHost {
    ui: Weak<MainWindow>,
    cur: RefCell<Option<Ctl>>,
    confirm: Confirm,
    os: Os,
    env: Env,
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
        ui.set_fd_remote_note(REMOTE_PENDING.into());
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
        wire!(on_fd_type_selected, |h, v| h.type_selected(&v));
        wire!(on_fd_accept, |h| h.accept());
        wire!(on_fd_cancel, |h| h.cancel());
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
        let dlg = FileDialog::new(
            mode,
            self.os,
            self.env.clone(),
            req.last.as_ref(),
            Init {
                name: req.name,
                start_tab: req.start_tab,
                start_dir: req.start_dir,
            },
        );
        let ctl = Ctl {
            dlg,
            cb: Some(cb),
            sel: None,
            rows: Rc::default(),
            drives: Rc::default(),
        };
        ui.set_fd_rows(ModelRc::from(ctl.rows.clone()));
        ui.set_fd_drives(ModelRc::from(ctl.drives.clone()));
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
        c.drives.set_vec(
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
        c.rows.set_vec(
            d.display_rows()
                .iter()
                .map(|s| s.as_str().into())
                .collect::<Vec<SharedString>>(),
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

    /// 画面のファイル名と場所の欄の値をモデルに渡す (決める前、移動の前)。
    fn pull_fields(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let name = ui.get_fd_name().to_string();
        let dir = ui.get_fd_dir().to_string();
        self.with(|c| {
            c.dlg.set_name(&name);
            c.dlg.set_dir_text(&dir);
        });
    }

    fn focus_name(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.invoke_fd_focus();
        }
    }

    fn tab_clicked(&self, i: i32) {
        self.pull_fields();
        let tab = if i == 1 {
            PlaceTab::Remote
        } else {
            PlaceTab::Local
        };
        self.with(|c| c.dlg.select_tab(tab));
        self.sync(false);
    }

    fn cycle_tab(&self, back: bool) {
        self.pull_fields();
        self.with(|c| c.dlg.cycle_tab(back));
        self.sync(false);
    }

    fn drive_selected(&self, v: &str) {
        self.with(|c| c.dlg.set_drive(v));
        self.sync(true);
    }

    fn go(&self) {
        self.pull_fields();
        self.with(|c| c.dlg.list_local(None));
        self.sync(true);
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
        let Some(o) = self.with(|c| c.dlg.activate(i.max(0) as usize)) else {
            return;
        };
        self.handle(o);
    }

    fn accept(self: &Rc<Self>) {
        self.pull_fields();
        let Some(o) = self.with(|c| c.dlg.accept()) else {
            return;
        };
        self.handle(o);
    }

    /// 決めた結果を処理する。
    fn handle(self: &Rc<Self>, o: Outcome) {
        match o {
            Outcome::Stay => self.sync(true),
            Outcome::Done(p) => self.close(Some(p)),
            Outcome::Confirm(path) => {
                self.sync(false);
                let host = self.clone();
                let detail = path.to_string_lossy().into_owned();
                let choice = Choice {
                    message: OVERWRITE_MESSAGE.to_string(),
                    detail,
                    buttons: OVERWRITE_BUTTONS.iter().map(|s| s.to_string()).collect(),
                    cancel: OVERWRITE_CANCEL,
                };
                (self.confirm)(
                    choice,
                    Box::new(move |i| {
                        if i == 0 {
                            let o = host.with(|c| c.dlg.finish_local(&path));
                            if let Some(Outcome::Done(p)) = o {
                                return host.close(Some(p));
                            }
                        }
                        host.focus_name(); // 確認を閉じるとフォーカスが本文に戻る
                    }),
                );
            }
        }
    }

    pub fn cancel(self: &Rc<Self>) {
        self.pull_fields();
        self.close(None);
    }

    /// 閉じる (決定も取り消しも)。最後の状態を `cb` に渡す (呼び出し側が保存する)。
    fn close(&self, result: Option<DocPath>) {
        let Some(mut c) = self.cur.borrow_mut().take() else {
            return;
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_fd_visible(false);
            ui.invoke_focus_editor();
        }
        let last = c.dlg.last_place();
        if let Some(cb) = c.cb.take() {
            cb(result, Some(last));
        }
    }
}
