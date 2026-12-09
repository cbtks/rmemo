//! ダイアログ (元の版の `fileops.Dialogs` に当たる)。
//!
//! - [`Dialogs`] は、ファイルを選ぶダイアログ (開く、名前を付けて保存) と、確認 (`choose`)、
//!   エラー (`error`) をまとめた trait。結果は callback で受ける。テストでは同じ形の
//!   `FakeDialogs` (scripted な答えを返す) に差し替える。
//! - [`SlintDialogs`] が本物。ファイルを選ぶダイアログは自作 (`ui/filedialog.slint`、`filedialog.rs`。
//!   ローカルとリモートのタブを持つ)。確認とエラーはメインウィンドウの上に重ねる Slint のダイアログ
//!   (`ui/dialog.slint`) で出す。出している間、キーとマウスは下のウィンドウに届かない。
//!   確認、エラー、認証の入力は 1 つずつ順に出す (ファイルのダイアログは別枠で、上書きの確認はその上に出る)。
//!
//! callback は、`App` を借りていない場所 (Slint のイベント) から呼ばれる。`FakeDialogs` のように
//! 呼び出しの中で同期に答えてもよい (`App` 側が `Link` で後から実行する)。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use memo_core::filedialog::Mode;
use memo_core::location::{DocPath, RemoteLocation};
use memo_core::osdep::{Env, Os};
use memo_core::remote::{Secret, SecretKind};
use memo_core::storage::{PlaceTab, RemoteLast};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use crate::MainWindow;
use crate::filedialog::FileHost;

/// 確認のダイアログ。ボタンは左から順に並ぶ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub message: String,
    pub detail: String,
    pub buttons: Vec<String>,
    /// ESC、C-g、ウィンドウを閉じる操作で選ばれるボタン。
    pub cancel: usize,
}

pub type ChoiceCb = Box<dyn FnOnce(usize)>;
/// ファイルのダイアログの答え。選んだ場所 (取り消しは `None`) と、閉じたときの最後の状態
/// (本物のダイアログだけが渡す。覚えて、セッションに保存する)。
pub type FileCb = Box<dyn FnOnce(Option<DocPath>, Option<RemoteLast>)>;

/// ファイルのダイアログを開くときの初めの状態 (元の版の `FileDialog` の引数)。
#[derive(Debug, Clone, Default)]
pub struct FileReq {
    /// ファイル名の欄の初めの値。
    pub name: String,
    /// 初めのタブ (None なら最後の状態)。
    pub start_tab: Option<PlaceTab>,
    /// ローカルの初めの場所 (None なら最後の状態)。
    pub start_dir: Option<PathBuf>,
    /// 最後の状態 (`session.json` の `remote_last`)。
    pub last: Option<RemoteLast>,
    /// リモートの初めの場所 (接続先と、そのパスを場所の欄に入れる)。
    pub start_remote: Option<RemoteLocation>,
    /// リモートのタブが操作を頼む口 (`App` が渡す)。無ければ、リモートのタブは使えない。
    pub link: Option<crate::app::Link>,
    /// 接続先の候補 (`~/.ssh/config` の Host)。
    pub hosts: Vec<String>,
}
/// 認証の入力の答え。取り消しは `None`。
pub type SecretCb = Box<dyn FnOnce(Option<Secret>)>;

/// 認証の入力のダイアログの見出し (元の版と同じ)。
pub fn secret_title(kind: SecretKind) -> &'static str {
    match kind {
        SecretKind::Passphrase => "パスフレーズ",
        SecretKind::Password => "パスワード",
    }
}

pub trait Dialogs {
    /// 「開く」のファイルダイアログ。取り消しは `None`。
    fn open_file(&self, req: FileReq, cb: FileCb);
    /// 「名前を付けて保存」のファイルダイアログ。`req.name` は初めに入れる名前、`req.start_dir` は初めに開く場所。
    fn save_file(&self, req: FileReq, cb: FileCb);
    /// ボタンを並べた確認。押されたボタンの番号を渡す。
    fn choose(&self, choice: Choice, cb: ChoiceCb);
    /// エラーの表示 (OK だけ)。答えを待たない。
    fn error(&self, message: &str);
    /// パスワード・パスフレーズの入力 (入力は隠す)。入力した文字列か、取り消しなら `None` を渡す。
    /// 値は渡すだけで、保存も記録もしない。
    fn ask_secret(&self, kind: SecretKind, prompt: &str, cb: SecretCb);
}

/// 出す順を待っているダイアログ。
enum Pending {
    Choice(Choice, Option<ChoiceCb>),
    Secret(SecretKind, String, SecretCb),
}

/// いま出しているダイアログの callback。
enum Shown {
    /// 確認 (エラーは `None`)。
    Choice(Option<ChoiceCb>),
    Secret(SecretCb),
}

#[derive(Default)]
struct State {
    queue: VecDeque<Pending>,
    shown: Option<Shown>,
}

/// 本物のダイアログ。
pub struct SlintDialogs {
    ui: Weak<MainWindow>,
    state: Rc<RefCell<State>>,
    files: Rc<FileHost>,
}

impl SlintDialogs {
    /// `ui` のダイアログの答え (`dlg-answered`) を受けるように結ぶ。
    pub fn new(ui: &MainWindow) -> Rc<SlintDialogs> {
        Self::with_env(ui, Os::current(), Env::from_process())
    }

    /// OS とホームを指定して作る (テスト用。ファイルのダイアログが、ホームの下の `Documents` などを使う)。
    pub fn with_env(ui: &MainWindow, os: Os, env: Env) -> Rc<SlintDialogs> {
        let state = Rc::new(RefCell::new(State::default()));
        let weak = ui.as_weak();
        {
            let state = state.clone();
            let weak = weak.clone();
            ui.on_dlg_answered(move |i| Self::answered(&weak, &state, i.max(0) as usize));
        }
        {
            let state = state.clone();
            let weak = weak.clone();
            ui.on_secret_answered(move |ok| Self::secret_answered(&weak, &state, ok));
        }
        let confirm: crate::filedialog::Confirm = {
            let state = state.clone();
            let weak = weak.clone();
            Rc::new(move |choice, cb| {
                state
                    .borrow_mut()
                    .queue
                    .push_back(Pending::Choice(choice, Some(cb)));
                Self::show_next(&weak, &state);
            })
        };
        let files = FileHost::new(ui, confirm, os, env);
        Rc::new(SlintDialogs {
            ui: weak,
            state,
            files,
        })
    }

    /// ダイアログを閉じた後のフォーカス。ファイルのダイアログの上に出していたなら、そこへ戻す
    /// (本文に戻ると、打った文字が下の本文に入る。元の版の `_regrab`)。
    fn refocus(ui: &MainWindow) {
        if ui.get_fd_visible() {
            ui.invoke_fd_focus();
        } else {
            ui.invoke_focus_editor();
        }
    }

    fn answered(ui: &Weak<MainWindow>, state: &Rc<RefCell<State>>, i: usize) {
        let cb = {
            let mut st = state.borrow_mut();
            match st.shown.take() {
                Some(Shown::Choice(cb)) => cb,
                other => {
                    st.shown = other;
                    return; // 確認を出していない (二重に届いた)
                }
            }
        };
        if let Some(ui) = ui.upgrade() {
            ui.set_dlg_visible(false);
            Self::refocus(&ui);
        }
        if let Some(cb) = cb {
            cb(i);
        }
        Self::show_next(ui, state);
    }

    /// 認証の入力が終わった (`ok` は OK。ESC、C-g、キャンセルは false)。入力欄は、読んだらすぐ空にする。
    fn secret_answered(ui: &Weak<MainWindow>, state: &Rc<RefCell<State>>, ok: bool) {
        let cb = {
            let mut st = state.borrow_mut();
            match st.shown.take() {
                Some(Shown::Secret(cb)) => cb,
                other => {
                    st.shown = other;
                    return;
                }
            }
        };
        let mut value = None;
        if let Some(ui) = ui.upgrade() {
            if ok {
                value = Some(Secret::new(ui.get_secret_text().to_string()));
            }
            ui.set_secret_text("".into());
            ui.set_secret_visible(false);
            Self::refocus(&ui);
            // 認証の入力の間だけ止めていた IME を戻す (フォーカスの先の入力欄が使う)
            crate::winit_hook::set_ime_allowed(&ui, true);
        }
        cb(value);
        Self::show_next(ui, state);
    }

    /// 何も出していなければ、待っている先頭を出す。
    fn show_next(ui: &Weak<MainWindow>, state: &Rc<RefCell<State>>) {
        let Some(ui) = ui.upgrade() else { return };
        let mut st = state.borrow_mut();
        if st.shown.is_some() {
            return;
        }
        let Some(p) = st.queue.pop_front() else {
            return;
        };
        match p {
            Pending::Choice(choice, cb) => {
                ui.set_dlg_message(choice.message.as_str().into());
                ui.set_dlg_detail(choice.detail.as_str().into());
                let labels: Vec<slint::SharedString> =
                    choice.buttons.iter().map(|b| b.as_str().into()).collect();
                ui.set_dlg_buttons(ModelRc::from(Rc::new(VecModel::from(labels))));
                ui.set_dlg_cancel(choice.cancel as i32);
                ui.set_dlg_sel(0);
                ui.set_dlg_visible(true);
                st.shown = Some(Shown::Choice(cb));
            }
            Pending::Secret(kind, prompt, cb) => {
                ui.set_secret_title(secret_title(kind).into());
                ui.set_secret_prompt(prompt.as_str().into());
                ui.set_secret_text("".into());
                ui.set_secret_visible(true);
                ui.invoke_secret_focus();
                // パスワードの欄では IME を使わない (Slint はフォーカスで IME を有効にするので、その後で止める)
                crate::winit_hook::set_ime_allowed(&ui, false);
                st.shown = Some(Shown::Secret(cb));
            }
        }
    }

    fn enqueue(&self, choice: Choice, cb: Option<ChoiceCb>) {
        self.state
            .borrow_mut()
            .queue
            .push_back(Pending::Choice(choice, cb));
        Self::show_next(&self.ui, &self.state);
    }
}

impl Dialogs for SlintDialogs {
    fn open_file(&self, req: FileReq, cb: FileCb) {
        self.files.open(Mode::Open, req, cb);
    }

    fn save_file(&self, req: FileReq, cb: FileCb) {
        self.files.open(Mode::Save, req, cb);
    }

    fn choose(&self, choice: Choice, cb: ChoiceCb) {
        self.enqueue(choice, Some(cb));
    }

    fn error(&self, message: &str) {
        self.enqueue(
            Choice {
                message: message.to_string(),
                detail: String::new(),
                buttons: vec!["OK".to_string()],
                cancel: 0,
            },
            None,
        );
    }

    fn ask_secret(&self, kind: SecretKind, prompt: &str, cb: SecretCb) {
        if self.ui.upgrade().is_none() {
            return cb(None); // 窓が無い: 取り消しとして扱う
        }
        self.state
            .borrow_mut()
            .queue
            .push_back(Pending::Secret(kind, prompt.to_string(), cb));
        Self::show_next(&self.ui, &self.state);
    }
}

/// テスト用。`choose` と `open_file` と `save_file` は用意した答えを順に返し、`error` は記録する。
/// 答えが無いのに呼ばれたら panic する (流れが想定と違う)。
#[cfg(test)]
pub use fake::FakeDialogs;

#[cfg(test)]
mod fake {
    use std::path::Path;

    use super::*;

    #[derive(Default)]
    pub struct FakeDialogs {
        pub open_answers: RefCell<VecDeque<Option<DocPath>>>,
        pub save_answers: RefCell<VecDeque<Option<DocPath>>>,
        pub choose_answers: RefCell<VecDeque<usize>>,
        /// 出した確認 (message, detail, buttons)。
        pub chooses: RefCell<Vec<(String, String, Vec<String>)>>,
        pub errors: RefCell<Vec<String>>,
        /// 「名前を付けて保存」に渡した初めの名前。
        pub save_names: RefCell<Vec<String>>,
        /// 「名前を付けて保存」に渡した初めの場所。
        pub save_dirs: RefCell<Vec<Option<PathBuf>>>,
        /// 「名前を付けて保存」に渡した初めのタブ。
        pub save_tabs: RefCell<Vec<Option<PlaceTab>>>,
        /// 「名前を付けて保存」に渡したリモートの初めの場所。
        pub save_remotes: RefCell<Vec<Option<RemoteLocation>>>,
        /// 「開く」に渡した要求。
        pub open_reqs: RefCell<Vec<FileReq>>,
        /// 認証の入力の答え (取り消しは `None`)。
        pub secret_answers: RefCell<VecDeque<Option<String>>>,
        /// 認証の入力に出した (kind, prompt)。
        pub secrets: RefCell<Vec<(SecretKind, String)>>,
    }

    impl FakeDialogs {
        pub fn new() -> Rc<FakeDialogs> {
            Rc::new(FakeDialogs::default())
        }

        pub fn answer_choose(&self, answers: &[usize]) {
            self.choose_answers
                .borrow_mut()
                .extend(answers.iter().copied());
        }

        pub fn answer_save(&self, p: Option<&Path>) {
            self.save_answers
                .borrow_mut()
                .push_back(p.map(|p| DocPath::Local(p.to_path_buf())));
        }

        /// ローカルでもリモートでもよい版。
        #[allow(dead_code)]
        pub fn answer_save_doc(&self, p: Option<DocPath>) {
            self.save_answers.borrow_mut().push_back(p);
        }

        pub fn answer_secret(&self, answers: &[Option<&str>]) {
            self.secret_answers
                .borrow_mut()
                .extend(answers.iter().map(|a| a.map(str::to_string)));
        }

        /// 認証の入力に出した (kind, prompt) の一覧。
        pub fn secret_prompts(&self) -> Vec<(SecretKind, String)> {
            self.secrets.borrow().clone()
        }

        pub fn answer_open(&self, p: Option<&Path>) {
            self.open_answers
                .borrow_mut()
                .push_back(p.map(|p| DocPath::Local(p.to_path_buf())));
        }

        /// ローカルでもリモートでもよい版。
        #[allow(dead_code)]
        pub fn answer_open_doc(&self, p: Option<DocPath>) {
            self.open_answers.borrow_mut().push_back(p);
        }

        /// 出した確認の message だけの一覧。
        pub fn choose_messages(&self) -> Vec<String> {
            self.chooses.borrow().iter().map(|c| c.0.clone()).collect()
        }

        /// 出した確認のボタンの一覧 (n 番目)。
        pub fn choose_buttons(&self, n: usize) -> Vec<String> {
            self.chooses.borrow()[n].2.clone()
        }

        pub fn choose_count(&self) -> usize {
            self.chooses.borrow().len()
        }

        pub fn error_list(&self) -> Vec<String> {
            self.errors.borrow().clone()
        }
    }

    impl Dialogs for FakeDialogs {
        fn open_file(&self, req: FileReq, cb: FileCb) {
            self.open_reqs.borrow_mut().push(req);
            let a = self
                .open_answers
                .borrow_mut()
                .pop_front()
                .expect("open_file の答えが無い");
            cb(a, None);
        }

        fn save_file(&self, req: FileReq, cb: FileCb) {
            self.save_names.borrow_mut().push(req.name);
            self.save_dirs.borrow_mut().push(req.start_dir);
            self.save_tabs.borrow_mut().push(req.start_tab);
            self.save_remotes.borrow_mut().push(req.start_remote);
            let a = self
                .save_answers
                .borrow_mut()
                .pop_front()
                .expect("save_file の答えが無い");
            cb(a, None);
        }

        fn choose(&self, choice: Choice, cb: ChoiceCb) {
            self.chooses.borrow_mut().push((
                choice.message.clone(),
                choice.detail.clone(),
                choice.buttons.clone(),
            ));
            let a = self
                .choose_answers
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| panic!("choose の答えが無い: {}", choice.message));
            cb(a);
        }

        fn error(&self, message: &str) {
            self.errors.borrow_mut().push(message.to_string());
        }

        fn ask_secret(&self, kind: SecretKind, prompt: &str, cb: SecretCb) {
            self.secrets.borrow_mut().push((kind, prompt.to_string()));
            let a = self
                .secret_answers
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| panic!("ask_secret の答えが無い: {prompt}"));
            cb(a.map(Secret::new));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 窓が無くてダイアログを出せないときも、cb は `None` で必ず呼ばれる
    /// (終了の流れが `quitting` のまま止まらない)。
    #[test]
    fn file_dialog_without_window_calls_cb_with_none() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = crate::MainWindow::new().unwrap();
        let d = SlintDialogs::with_env(&ui, Os::Linux, Env::new("/nonexistent-home"));
        drop(ui);
        type Got = Vec<(Option<DocPath>, Option<RemoteLast>)>;
        let got: Rc<RefCell<Got>> = Rc::default();
        let g = got.clone();
        d.open_file(
            FileReq::default(),
            Box::new(move |p, l| g.borrow_mut().push((p, l))),
        );
        let g = got.clone();
        d.save_file(
            FileReq {
                name: "a.txt".into(),
                ..FileReq::default()
            },
            Box::new(move |p, l| g.borrow_mut().push((p, l))),
        );
        assert_eq!(*got.borrow(), vec![(None, None), (None, None)]);
    }
}
