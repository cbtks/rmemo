//! ダイアログ (元の版の `fileops.Dialogs` に当たる)。
//!
//! - [`Dialogs`] は、ファイルを選ぶダイアログ (開く、名前を付けて保存) と、確認 (`choose`)、
//!   エラー (`error`) をまとめた trait。結果は callback で受ける。テストでは同じ形の
//!   `FakeDialogs` (scripted な答えを返す) に差し替える。
//! - [`SlintDialogs`] が本物。ファイルを選ぶダイアログは rfd (非同期) を `slint::spawn_local` で待つ。
//!   確認とエラーはメインウィンドウの上に重ねる Slint のダイアログ (`ui/dialog.slint`) で出す。
//!   出している間、キーとマウスは下のウィンドウに届かない。ダイアログは 1 つずつ順に出す。
//!
//! callback は、`App` を借りていない場所 (Slint のイベント) から呼ばれる。`FakeDialogs` のように
//! 呼び出しの中で同期に答えてもよい (`App` 側が `Link` で後から実行する)。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use memo_core::remote::{Secret, SecretKind};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use crate::MainWindow;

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
pub type PathCb = Box<dyn FnOnce(Option<PathBuf>)>;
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
    fn open_file(&self, cb: PathCb);
    /// 「名前を付けて保存」のファイルダイアログ。`initial_name` は初めに入れる名前、`dir` は初めに開く場所。
    fn save_file(&self, initial_name: &str, dir: Option<&Path>, cb: PathCb);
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
}

impl SlintDialogs {
    /// `ui` のダイアログの答え (`dlg-answered`) を受けるように結ぶ。
    pub fn new(ui: &MainWindow) -> Rc<SlintDialogs> {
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
        Rc::new(SlintDialogs { ui: weak, state })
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
            ui.invoke_focus_editor();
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
            ui.invoke_focus_editor();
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

    /// 親ウィンドウ (ダイアログを前面に出す相手) を付ける。取れなければそのまま。
    fn with_parent(&self, dlg: rfd::AsyncFileDialog) -> rfd::AsyncFileDialog {
        use slint::winit_030::WinitWindowAccessor;
        let Some(ui) = self.ui.upgrade() else {
            return dlg;
        };
        let mut slot = Some(dlg);
        ui.window().with_winit_window(|w| {
            if let Some(d) = slot.take() {
                slot = Some(d.set_parent(w));
            }
        });
        slot.expect("ダイアログは必ず戻す")
    }

    fn run_file_dialog(&self, dlg: rfd::AsyncFileDialog, save: bool, cb: PathCb) {
        let dlg = self.with_parent(dlg);
        // spawn_local が失敗しても cb を取り戻して None で呼べるよう、共有の入れ物に入れる
        let slot: Rc<RefCell<Option<PathCb>>> = Rc::new(RefCell::new(Some(cb)));
        let in_fut = slot.clone();
        let fut = async move {
            let picked = if save {
                dlg.save_file().await
            } else {
                dlg.pick_file().await
            };
            if let Some(cb) = in_fut.borrow_mut().take() {
                cb(picked.map(|h| h.path().to_path_buf()));
            }
        };
        // イベントループが無い (起動前など) ときは取り消しとして扱う
        if let Err(e) = slint::spawn_local(fut) {
            // テストでは実際のデータの場所に書かない
            #[cfg(not(test))]
            crate::errlog::write(&format!("[rmemo] ファイルダイアログを出せません: {e}"));
            #[cfg(test)]
            let _ = e;
            let cb = slot.borrow_mut().take();
            if let Some(cb) = cb {
                cb(None);
            }
        }
    }
}

/// ファイルの種類の欄 (名前, 拡張子)。元の Windows 版 (`tkui/filedialog.py` の `TYPE_LABELS`) と同じ
/// 2 種類で、最初のものが初めに選ばれている。開くは「すべてのファイル」が、保存は「テキスト ファイル」が
/// 初めの種類 (元の版の `kind`)。拡張子 `*` は「すべて」(Windows では `*.*`、portal と GTK では `*`)。
pub fn file_filters(save: bool) -> [(&'static str, &'static str); 2] {
    const TEXT: (&str, &str) = ("テキスト ファイル (*.txt)", "txt");
    const ALL: (&str, &str) = ("すべてのファイル (*.*)", "*");
    if save { [TEXT, ALL] } else { [ALL, TEXT] }
}

fn with_filters(mut dlg: rfd::AsyncFileDialog, save: bool) -> rfd::AsyncFileDialog {
    for (name, ext) in file_filters(save) {
        dlg = dlg.add_filter(name, &[ext]);
    }
    dlg
}

impl Dialogs for SlintDialogs {
    fn open_file(&self, cb: PathCb) {
        let dlg = with_filters(rfd::AsyncFileDialog::new().set_title("開く"), false);
        self.run_file_dialog(dlg, false, cb);
    }

    fn save_file(&self, initial_name: &str, dir: Option<&Path>, cb: PathCb) {
        let mut dlg = with_filters(
            rfd::AsyncFileDialog::new().set_title("名前を付けて保存"),
            true,
        );
        if !initial_name.is_empty() {
            dlg = dlg.set_file_name(initial_name);
        }
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        self.run_file_dialog(dlg, true, cb);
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
    use super::*;

    #[derive(Default)]
    pub struct FakeDialogs {
        pub open_answers: RefCell<VecDeque<Option<PathBuf>>>,
        pub save_answers: RefCell<VecDeque<Option<PathBuf>>>,
        pub choose_answers: RefCell<VecDeque<usize>>,
        /// 出した確認 (message, detail, buttons)。
        pub chooses: RefCell<Vec<(String, String, Vec<String>)>>,
        pub errors: RefCell<Vec<String>>,
        /// 「名前を付けて保存」に渡した初めの名前。
        pub save_names: RefCell<Vec<String>>,
        /// 「名前を付けて保存」に渡した初めの場所。
        pub save_dirs: RefCell<Vec<Option<PathBuf>>>,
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
                .push_back(p.map(Path::to_path_buf));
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
                .push_back(p.map(Path::to_path_buf));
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
        fn open_file(&self, cb: PathCb) {
            let a = self
                .open_answers
                .borrow_mut()
                .pop_front()
                .expect("open_file の答えが無い");
            cb(a);
        }

        fn save_file(&self, initial_name: &str, dir: Option<&Path>, cb: PathCb) {
            self.save_names.borrow_mut().push(initial_name.to_string());
            self.save_dirs.borrow_mut().push(dir.map(Path::to_path_buf));
            let a = self
                .save_answers
                .borrow_mut()
                .pop_front()
                .expect("save_file の答えが無い");
            cb(a);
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

    /// イベントループが無くてダイアログを出せないときも、cb は `None` で必ず呼ばれる
    /// (終了の流れが `quitting` のまま止まらない)。
    #[test]
    fn file_dialog_failure_calls_cb_with_none() {
        i_slint_backend_testing::init_no_event_loop();
        let d = SlintDialogs {
            ui: Weak::default(),
            state: Rc::new(RefCell::new(State::default())),
        };
        let got: Rc<RefCell<Vec<Option<PathBuf>>>> = Rc::default();
        let g = got.clone();
        d.open_file(Box::new(move |p| g.borrow_mut().push(p)));
        let g = got.clone();
        d.save_file("a.txt", None, Box::new(move |p| g.borrow_mut().push(p)));
        assert_eq!(*got.borrow(), vec![None, None]);
    }

    /// 種類の欄は元の Windows 版と同じ 2 種類。保存は「テキスト」、開くは「すべて」が初め。
    #[test]
    fn file_filters_follow_the_original() {
        let save = file_filters(true);
        assert_eq!(save[0], ("テキスト ファイル (*.txt)", "txt"));
        assert_eq!(save[1], ("すべてのファイル (*.*)", "*"));
        let open = file_filters(false);
        assert_eq!(open[0], ("すべてのファイル (*.*)", "*"));
        assert_eq!(open[1], ("テキスト ファイル (*.txt)", "txt"));
    }
}
