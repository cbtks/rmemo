//! タブの帯で、どのタブの見出しを見せるか (見える範囲) を決める純粋な関数。
//! 元の memo-windows の `tkui/tabstrip.py` を移した。幅は論理 px (`f32`)。
//!
//! - `widths[i]` は i 番目のタブの幅。
//! - 範囲は「先頭 `first` から、`avail` に収まるだけ並べた連続のタブ」。最低 1 つは入れる。
//! - 選んでいるタブ (`selected`) は、いつも見せる。
//! - `follow` が真 (選択・追加・削除・幅の変更の後) なら、選んだタブが入るように範囲を最小限ずらす。
//!   偽 (◀ ▶・ホイールで送った後) なら、範囲は送ったままにし、選んだタブの幅を先に `avail` から
//!   引いてから範囲を決め、選んだタブを範囲の外に加えて見せる。
//! - 右に余りがあって左に戻せるなら戻す (`first` を [`max_first`] 以下に抑える)。

/// すべてのタブが `avail` に収まるか (◀ ▶ ▼ を隠すかの判定)。
pub fn fits_all(widths: &[f32], avail: f32) -> bool {
    widths.iter().sum::<f32>() <= avail
}

/// `first` から並べて合計が `budget` に収まる最後の添字。1 つも収まらなければ `None`。
fn end(widths: &[f32], budget: f32, first: usize) -> Option<usize> {
    let mut total = 0.0;
    let mut last = None;
    for (i, w) in widths.iter().enumerate().skip(first) {
        total += w;
        if total > budget {
            break;
        }
        last = Some(i);
    }
    last
}

/// 先頭 `first` の範囲 (first, last)。`last < first` なら範囲は空 (選んだタブだけを見せる)。
/// `last` は `isize` で、空のときは `first - 1`。
fn span(widths: &[f32], avail: f32, first: usize, selected: Option<usize>) -> (usize, isize) {
    let last = end(widths, avail, first).map_or(first as isize, |l| l.max(first) as isize);
    match selected {
        Some(s) if !(first <= s && s as isize <= last) => {
            let l =
                end(widths, avail - widths[s], first).map_or(first as isize - 1, |l| l as isize);
            (first, l)
        }
        _ => (first, last),
    }
}

/// 範囲が末尾のタブまで届く、いちばん小さい `first`。
pub fn max_first(widths: &[f32], avail: f32, selected: Option<usize>) -> usize {
    let n = widths.len();
    (0..n)
        .find(|&f| span(widths, avail, f, selected).1 >= n as isize - 1)
        .unwrap_or(n.saturating_sub(1))
}

fn normalize(
    widths: &[f32],
    avail: f32,
    first: usize,
    selected: Option<usize>,
) -> (usize, Option<usize>) {
    let n = widths.len();
    let selected = selected.filter(|&s| s < n);
    let first = first.min(n.saturating_sub(1));
    (first.min(max_first(widths, avail, selected)), selected)
}

/// 新しい `first` と、見せるタブの添字 (昇順) を返す。
pub fn layout(
    widths: &[f32],
    avail: f32,
    first: usize,
    selected: Option<usize>,
    follow: bool,
) -> (usize, Vec<usize>) {
    if widths.is_empty() {
        return (0, vec![]);
    }
    let (mut first, selected) = normalize(widths, avail, first, selected);
    if follow && let Some(sel) = selected {
        if sel < first {
            first = sel;
        } else if sel as isize > span(widths, avail, first, None).1 {
            first = sel;
            while first > 0 && end(widths, avail, first - 1).is_some_and(|e| e >= sel) {
                first -= 1;
            }
        }
    }
    let (start, last) = span(widths, avail, first, selected);
    let mut shown: Vec<usize> = (start as isize..=last).map(|i| i as usize).collect();
    if let Some(s) = selected
        && !shown.contains(&s)
    {
        shown.push(s);
        shown.sort_unstable();
    }
    (first, shown)
}

/// 範囲の先頭を `delta` だけ送った新しい `first`。
pub fn scroll(
    widths: &[f32],
    avail: f32,
    first: usize,
    delta: isize,
    selected: Option<usize>,
) -> usize {
    if widths.is_empty() {
        return 0;
    }
    let (first, selected) = normalize(widths, avail, first, selected);
    let target = (first as isize + delta).max(0) as usize;
    target.min(max_first(widths, avail, selected))
}

/// (◀ を押せるか, ▶ を押せるか)。
pub fn can_scroll(
    widths: &[f32],
    avail: f32,
    first: usize,
    selected: Option<usize>,
) -> (bool, bool) {
    if widths.is_empty() {
        return (false, false);
    }
    let (first, selected) = normalize(widths, avail, first, selected);
    (first > 0, first < max_first(widths, avail, selected))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(n: usize) -> Vec<f32> {
        vec![100.0; n]
    }

    #[test]
    fn test_fits_all() {
        assert!(fits_all(&[100.0, 100.0], 200.0));
        assert!(!fits_all(&[100.0, 100.0], 199.0));
    }

    #[test]
    fn test_max_first() {
        assert_eq!(max_first(&ws(10), 650.0, None), 4);
        assert_eq!(max_first(&ws(10), 650.0, Some(0)), 5);
    }

    #[test]
    fn test_layout_docs() {
        assert_eq!(layout(&ws(30), 650.0, 0, Some(29), true).0, 24);
        assert_eq!(layout(&ws(30), 650.0, 24, Some(3), true).0, 3);
        assert_eq!(
            layout(&ws(30), 650.0, 10, Some(0), false),
            (10, vec![0, 10, 11, 12, 13, 14])
        );
        assert_eq!(
            layout(&ws(8), 650.0, 5, Some(7), true),
            (2, vec![2, 3, 4, 5, 6, 7])
        );
    }

    #[test]
    fn test_layout_edge() {
        assert_eq!(layout(&[], 100.0, 3, None, true), (0, vec![]));
        // 1 つも収まらなくても選んだタブだけは見せる
        let (f, shown) = layout(&[500.0, 500.0], 100.0, 0, Some(1), true);
        assert_eq!((f, shown), (1, vec![1]));
        // 選んだタブが無いときは範囲だけ
        let (_, shown) = layout(&ws(30), 350.0, 2, None, false);
        assert_eq!(shown, vec![2, 3, 4]);
        // 範囲外の selected は無いものとする
        assert_eq!(layout(&ws(3), 1000.0, 0, Some(9), true), (0, vec![0, 1, 2]));
    }

    #[test]
    fn test_scroll() {
        assert_eq!(scroll(&ws(30), 650.0, 0, -1, None), 0);
        assert_eq!(scroll(&ws(30), 650.0, 24, 1, None), 24);
        assert_eq!(scroll(&ws(30), 650.0, 23, 1, Some(0)), 24);
        assert_eq!(scroll(&ws(30), 650.0, 3, 1, None), 4);
        assert_eq!(scroll(&[], 650.0, 3, 1, None), 0);
    }

    #[test]
    fn test_can_scroll() {
        assert_eq!(can_scroll(&ws(30), 650.0, 0, None), (false, true));
        assert_eq!(can_scroll(&ws(3), 650.0, 0, None), (false, false));
        assert_eq!(can_scroll(&ws(30), 650.0, 24, None), (true, false));
    }

    #[test]
    fn test_selected_always_shown() {
        for first in 0..30 {
            for sel in 0..30 {
                for follow in [false, true] {
                    let (_, shown) = layout(&ws(30), 650.0, first, Some(sel), follow);
                    assert!(shown.contains(&sel), "{first} {sel} {follow}");
                }
            }
        }
    }
}
