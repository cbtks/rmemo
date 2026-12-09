//! undo / redo の履歴とまとまり、`modified` の追跡。

use super::Editor;

/// 編集 1 回の記録。`pos` から `removed` を消して `inserted` を入れた。
#[derive(Debug, Clone)]
pub(super) struct Edit {
    pub pos: usize,
    pub removed: String,
    pub inserted: String,
}

/// undo の 1 単位。
#[derive(Debug, Clone)]
struct Group {
    edits: Vec<Edit>,
    cursor_before: usize,
    cursor_after: usize,
    /// まとまりの前後の本文の状態の番号 (`modified` の判定に使う)。
    state_before: u64,
    state_after: u64,
    /// 1 文字ずつの入力のまとまり (続きの入力をまとめられる)。
    typing: bool,
}

#[derive(Debug, Default)]
pub(super) struct History {
    undo: Vec<Group>,
    redo: Vec<Group>,
    open: Option<Group>,
    depth: usize,
    /// 直前が入力のまとまりなら、その入力の後のカーソル位置。
    typing_end: Option<usize>,
    /// 今の本文の状態の番号。編集のたびに新しい番号になり、undo / redo で元の番号に戻る。
    cur_state: u64,
    /// 保存した時点の状態の番号。
    saved_state: u64,
    next_state: u64,
}

impl History {
    pub fn break_typing(&mut self) {
        self.typing_end = None;
    }

    pub fn set_typing_end(&mut self, pos: usize) {
        self.typing_end = Some(pos);
    }

    pub fn touch_state(&mut self) {
        self.next_state += 1;
        self.cur_state = self.next_state;
    }

    /// 編集をまとまりに記録する。やり直しの履歴は捨てる。
    pub fn record(&mut self, e: Edit) {
        self.redo.clear();
        if let Some(g) = self.open.as_mut() {
            g.edits.push(e);
        }
    }

    pub fn mark_open_as_typing(&mut self) {
        if let Some(g) = self.open.as_mut() {
            g.typing = true;
        }
    }

    /// 1 文字の入力を、直前の入力のまとまりに続けられるか。
    pub fn can_extend_typing(&self, cursor: usize) -> bool {
        self.open.is_none()
            && self.typing_end == Some(cursor)
            && self.undo.last().is_some_and(|g| g.typing)
    }

    pub fn extend_typing(&mut self, e: Edit, cursor_after: usize) {
        self.redo.clear();
        if let Some(g) = self.undo.last_mut() {
            g.edits.push(e);
            g.cursor_after = cursor_after;
            g.state_after = self.cur_state;
        }
        self.typing_end = Some(cursor_after);
    }

    /// 履歴を捨てて、今を保存した状態にする。
    pub fn reset(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = None;
        self.depth = 0;
        self.typing_end = None;
        self.touch_state();
        self.saved_state = self.cur_state;
    }

    pub fn modified(&self) -> bool {
        self.cur_state != self.saved_state
    }

    pub fn mark_saved(&mut self) {
        self.saved_state = self.cur_state;
        self.typing_end = None;
    }

    /// 保存済みとは違う状態にする (UI から「変更あり」にしたいとき)。
    pub fn mark_modified(&mut self) {
        if self.cur_state == self.saved_state {
            self.touch_state();
        }
    }
}

impl Editor {
    /// 以降の編集を 1 つの undo のまとまりにする (GTK の `begin_user_action`)。入れ子にできる。
    pub fn begin_user_action(&mut self) {
        if self.history.depth == 0 {
            self.history.typing_end = None;
            self.history.open = Some(Group {
                edits: Vec::new(),
                cursor_before: self.cursor,
                cursor_after: self.cursor,
                state_before: self.history.cur_state,
                state_after: self.history.cur_state,
                typing: false,
            });
        }
        self.history.depth += 1;
    }

    /// `begin_user_action` に対応するまとまりの終わり。最も外側で閉じたときに履歴に積む。
    /// 編集が無ければ何も積まない。
    pub fn end_user_action(&mut self) {
        if self.history.depth == 0 {
            return;
        }
        self.history.depth -= 1;
        if self.history.depth == 0 {
            self.close_group();
        }
    }

    fn close_group(&mut self) {
        self.history.depth = 0;
        if let Some(mut g) = self.history.open.take()
            && !g.edits.is_empty()
        {
            g.cursor_after = self.cursor;
            g.state_after = self.history.cur_state;
            self.history.undo.push(g);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
            || self
                .history
                .open
                .as_ref()
                .is_some_and(|g| !g.edits.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// 1 まとまり元に戻す。戻すものが無ければ false。リージョンの状態は変えない。
    pub fn undo(&mut self) -> bool {
        if !self.is_loaded() {
            return false;
        }
        self.close_group();
        let Some(g) = self.history.undo.pop() else {
            return false;
        };
        for e in g.edits.iter().rev() {
            let n = e.inserted.chars().count();
            self.replace_raw(e.pos, n, &e.removed);
        }
        self.history.cur_state = g.state_before;
        self.set_cursor(g.cursor_before);
        self.history.redo.push(g);
        true
    }

    /// 1 まとまりやり直す。無ければ false。
    pub fn redo(&mut self) -> bool {
        if !self.is_loaded() {
            return false;
        }
        self.close_group();
        let Some(g) = self.history.redo.pop() else {
            return false;
        };
        for e in g.edits.iter() {
            let n = e.removed.chars().count();
            self.replace_raw(e.pos, n, &e.inserted);
        }
        self.history.cur_state = g.state_after;
        self.set_cursor(g.cursor_after);
        self.history.undo.push(g);
        true
    }

    /// 保存した時点から変わっているか。undo で保存時点に戻れば false に戻る。
    pub fn modified(&self) -> bool {
        self.history.modified()
    }

    /// 今を保存した状態にする (`set_modified(False)`)。入力のまとめも切る。
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// 変更ありにする (`set_modified(True)`)。すでに変更ありなら何もしない。
    pub fn mark_modified(&mut self) {
        self.history.mark_modified();
    }

    /// 履歴を捨てる (元に戻せない操作の後)。
    pub(super) fn reset_history(&mut self) {
        self.history.reset();
    }
}
