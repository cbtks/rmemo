//! ウィンドウの位置とディスプレイの構成。保存した位置を、次の起動で使ってよいかを判定する。
//!
//! 座標と大きさは物理 px (窓の幅だけは、session.json の `window` と同じ論理 px で受け取る)。
//! 窓やディスプレイから値を取るのは UI の層 (`rmemo`) で、ここは計算だけをする。
//! session.json の `window_position` の読み書きは `storage`。

use serde::Serialize;
use serde_json::Value;

/// 窓の上端の帯の高さ。つかんで動かせる部分 (タイトル バー) とみなす。
const BAND_HEIGHT: u32 = 32;
/// 帯が 1 つのディスプレイと重なっていなければならない幅と高さ。
const MIN_VISIBLE: (i64, i64) = (100, 16);

/// ディスプレイ 1 台の、左上の座標と解像度。項目の順は、並べ替えの順 (左上の座標が先) でもある。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Display {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Display {
    fn from_value(v: &Value) -> Option<Self> {
        let size = |k| u32_of(v, k).filter(|n| *n > 0);
        Some(Display {
            x: i32_of(v, "x")?,
            y: i32_of(v, "y")?,
            width: size("width")?,
            height: size("height")?,
        })
    }
}

/// 終了したときの窓の位置 (枠を含む左上) と、そのときのディスプレイの構成。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowPosition {
    pub x: i32,
    pub y: i32,
    pub displays: Vec<Display>,
}

impl WindowPosition {
    /// `displays` は左上の座標の順に並べる。
    pub fn new(x: i32, y: i32, mut displays: Vec<Display>) -> Self {
        displays.sort_unstable();
        WindowPosition { x, y, displays }
    }

    /// session.json の値から作る。形が違う、範囲に入らない値がある、`displays` が空のときは `None`。
    pub fn from_value(v: &Value) -> Option<Self> {
        let displays = v
            .get("displays")?
            .as_array()?
            .iter()
            .map(Display::from_value)
            .collect::<Option<Vec<_>>>()?;
        if displays.is_empty() {
            return None;
        }
        Some(Self::new(i32_of(v, "x")?, i32_of(v, "y")?, displays))
    }
}

fn i32_of(v: &Value, key: &str) -> Option<i32> {
    v.get(key)?.as_i64()?.try_into().ok()
}

fn u32_of(v: &Value, key: &str) -> Option<u32> {
    v.get(key)?.as_u64()?.try_into().ok()
}

/// 保存した位置を使わない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discard {
    /// 今のディスプレイの一覧が空 (取れなかった)。
    NoDisplays,
    /// ディスプレイの構成 (数、解像度、並べ方) が違う。
    DisplaysChanged,
    /// 窓の上端が、どのディスプレイにも十分に見えない。
    OffScreen,
}

/// 保存した位置を使ってよければ返す。`now` は今のディスプレイの一覧 (順序は問わない)。
/// `width` は窓の幅 (論理 px)、`min_scale` は今のディスプレイの拡大率のうち最も小さいもの。
/// 窓を作る前は、どのディスプレイの拡大率になるかが決まらないので、幅を小さめに見て、迷う位置では戻さない。
pub fn restore(
    saved: &WindowPosition,
    now: &[Display],
    width: u32,
    min_scale: f64,
) -> Result<(i32, i32), Discard> {
    if now.is_empty() {
        return Err(Discard::NoDisplays);
    }
    let sorted = |displays: &[Display]| {
        let mut v = displays.to_vec();
        v.sort_unstable();
        v
    };
    if sorted(now) != sorted(&saved.displays) {
        return Err(Discard::DisplaysChanged);
    }
    let width = physical_width(width, min_scale);
    let visible = now.iter().any(|d| {
        overlap((saved.x, width), (d.x, d.width)) >= MIN_VISIBLE.0
            && overlap((saved.y, BAND_HEIGHT), (d.y, d.height)) >= MIN_VISIBLE.1
    });
    if visible {
        Ok((saved.x, saved.y))
    } else {
        Err(Discard::OffScreen)
    }
}

/// 論理 px の幅を物理 px にする。拡大率が正の有限の値でなければ 1 とみなす。範囲を超えたら `u32` に丸める。
fn physical_width(logical: u32, scale: f64) -> u32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    // `as` は範囲の外を飽和させる
    (f64::from(logical) * scale).round() as u32
}

/// (始点, 長さ) の 2 つの区間が重なる長さ (離れていれば 0 以下)。あふれないよう `i64` で計算する。
fn overlap(a: (i32, u32), b: (i32, u32)) -> i64 {
    let end = |(start, len): (i32, u32)| i64::from(start) + i64::from(len);
    end(a).min(end(b)) - i64::from(a.0.max(b.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MAIN: Display = display(0, 0, 1920, 1080);
    /// 主ディスプレイの左上にある 2 台目 (座標が負)。
    const LEFT: Display = display(-2560, -200, 2560, 1440);
    const WIDTH: u32 = 1000;

    const fn display(x: i32, y: i32, width: u32, height: u32) -> Display {
        Display {
            x,
            y,
            width,
            height,
        }
    }

    /// 構成が変わっていないときの判定 (拡大率 1)。
    fn same(x: i32, y: i32, displays: &[Display], width: u32) -> Result<(i32, i32), Discard> {
        restore(
            &WindowPosition::new(x, y, displays.to_vec()),
            displays,
            width,
            1.0,
        )
    }

    #[test]
    fn new_sorts_displays() {
        let p = WindowPosition::new(1, 2, vec![MAIN, LEFT]);
        assert_eq!(p.displays, [LEFT, MAIN]);
    }

    #[test]
    fn same_displays_restore() {
        assert_eq!(same(120, 80, &[MAIN], WIDTH), Ok((120, 80)));
    }

    #[test]
    fn order_of_displays_is_ignored() {
        let saved = WindowPosition::new(120, 80, vec![MAIN, LEFT]);
        assert_eq!(restore(&saved, &[MAIN, LEFT], WIDTH, 1.0), Ok((120, 80)));
        assert_eq!(restore(&saved, &[LEFT, MAIN], WIDTH, 1.0), Ok((120, 80)));
        // 並べ替えていない保存 (手で書き換えたものなど) でも同じ
        let unsorted = WindowPosition {
            x: 120,
            y: 80,
            displays: vec![MAIN, LEFT],
        };
        assert_eq!(restore(&unsorted, &[LEFT, MAIN], WIDTH, 1.0), Ok((120, 80)));
    }

    #[test]
    fn changed_displays_discard() {
        let saved = WindowPosition::new(120, 80, vec![MAIN, LEFT]);
        let cases: [(&str, &[Display]); 5] = [
            ("数が減った", &[MAIN]),
            ("数が増えた", &[MAIN, LEFT, display(1920, 0, 1920, 1080)]),
            ("幅が違う", &[display(0, 0, 1680, 1080), LEFT]),
            ("高さが違う", &[display(0, 0, 1920, 1200), LEFT]),
            ("並べ方が違う", &[MAIN, display(1920, -200, 2560, 1440)]),
        ];
        for (name, now) in cases {
            assert_eq!(
                restore(&saved, now, WIDTH, 1.0),
                Err(Discard::DisplaysChanged),
                "{name}"
            );
        }
    }

    #[test]
    fn empty_display_list_discards() {
        let saved = WindowPosition::new(120, 80, vec![MAIN]);
        assert_eq!(restore(&saved, &[], WIDTH, 1.0), Err(Discard::NoDisplays));
        // 保存した側も空なら同じ構成だが、使わない
        assert_eq!(same(120, 80, &[], WIDTH), Err(Discard::NoDisplays));
    }

    #[test]
    fn off_screen_discards() {
        for (x, y) in [(3000, 100), (-1500, 100), (100, 2000), (100, -2000)] {
            assert_eq!(
                same(x, y, &[MAIN], WIDTH),
                Err(Discard::OffScreen),
                "{x},{y}"
            );
        }
    }

    #[test]
    fn only_top_edge_off_screen_discards() {
        // 窓の下の方は見えるが、上端 (つかむ所) が画面の外
        assert_eq!(same(100, -40, &[MAIN], WIDTH), Err(Discard::OffScreen));
    }

    #[test]
    fn slightly_outside_restores() {
        for (x, y) in [(-8, 0), (1000, 100), (100, -8), (100, 1040)] {
            assert_eq!(same(x, y, &[MAIN], WIDTH), Ok((x, y)), "{x},{y}");
        }
    }

    #[test]
    fn second_display_with_negative_origin_restores() {
        assert_eq!(same(-2000, -150, &[MAIN, LEFT], WIDTH), Ok((-2000, -150)));
    }

    #[test]
    fn visible_threshold() {
        // 幅 100 / 99 (右端と左端)
        assert!(same(1820, 100, &[MAIN], WIDTH).is_ok());
        assert!(same(1821, 100, &[MAIN], WIDTH).is_err());
        assert!(same(-900, 100, &[MAIN], WIDTH).is_ok());
        assert!(same(-901, 100, &[MAIN], WIDTH).is_err());
        // 高さ 16 / 15 (下端と上端)
        assert!(same(100, 1064, &[MAIN], WIDTH).is_ok());
        assert!(same(100, 1065, &[MAIN], WIDTH).is_err());
        assert!(same(100, -16, &[MAIN], WIDTH).is_ok());
        assert!(same(100, -17, &[MAIN], WIDTH).is_err());
        // 2 台にまたがるときは、合計ではなく、どれか 1 台で満たす
        let right = display(1920, 0, 1920, 1080);
        assert!(same(1821, 100, &[MAIN, right], 198).is_err());
        assert!(same(1820, 100, &[MAIN, right], 198).is_ok());
    }

    #[test]
    fn width_is_scaled_by_min_scale() {
        // 論理 1000 px の窓の左端が x = -1350 のとき、見える幅は拡大率 1.45 で 100、1.449 で 99
        let saved = WindowPosition::new(-1350, 100, vec![MAIN]);
        assert_eq!(restore(&saved, &[MAIN], WIDTH, 1.45), Ok((-1350, 100)));
        assert_eq!(
            restore(&saved, &[MAIN], WIDTH, 1.449),
            Err(Discard::OffScreen)
        );
        // 正の有限の値でない拡大率は 1 とみなす
        let saved = WindowPosition::new(-900, 100, vec![MAIN]);
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                restore(&saved, &[MAIN], WIDTH, scale),
                Ok((-900, 100)),
                "{scale}"
            );
        }
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        for (x, y) in [(i32::MAX, i32::MAX), (i32::MIN, i32::MIN)] {
            assert_eq!(same(x, y, &[MAIN], u32::MAX), Err(Discard::OffScreen));
        }
        let huge = display(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
        assert_eq!(same(0, 0, &[huge], u32::MAX), Ok((0, 0)));
        let far = display(i32::MAX, i32::MAX, u32::MAX, u32::MAX);
        assert_eq!(
            same(i32::MAX, i32::MAX, &[far], u32::MAX),
            Ok((i32::MAX, i32::MAX))
        );
        // 幅に大きな拡大率を掛けても u32 に収める
        let saved = WindowPosition::new(i32::MIN, 0, vec![MAIN]);
        assert_eq!(restore(&saved, &[MAIN], u32::MAX, 1e10), Ok((i32::MIN, 0)));
    }

    #[test]
    fn from_value_accepts_good_shape_and_sorts() {
        let v = json!({
            "x": -120, "y": 80,
            "displays": [
                {"x": 0, "y": 0, "width": 1920, "height": 1080},
                {"x": -2560, "y": -200, "width": 2560, "height": 1440},
            ],
        });
        assert_eq!(
            WindowPosition::from_value(&v),
            Some(WindowPosition {
                x: -120,
                y: 80,
                displays: vec![LEFT, MAIN],
            })
        );
    }

    #[test]
    fn from_value_rejects_wrong_shape() {
        let d = json!({"x": 0, "y": 0, "width": 1920, "height": 1080});
        let with_display = |d: Value| json!({"x": 1, "y": 2, "displays": [d]});
        for bad in [
            Value::Null,
            json!("1x2"),
            json!(5),
            json!({}),
            json!([1, 2, [[0, 0, 1920, 1080]]]),
            json!({"x": 1, "y": 2}),
            json!({"x": 1, "y": 2, "displays": []}),
            json!({"x": 1, "y": 2, "displays": "x"}),
            json!({"x": "1", "y": 2, "displays": [d]}),
            json!({"x": 1.5, "y": 2, "displays": [d]}),
            json!({"x": 1, "displays": [d]}),
            json!({"x": 2_147_483_648_i64, "y": 2, "displays": [d]}),
            json!({"x": 1, "y": -2_147_483_649_i64, "displays": [d]}),
            with_display(json!(1)),
            with_display(json!({"x": 0, "y": 0, "width": 0, "height": 1080})),
            with_display(json!({"x": 0, "y": 0, "width": 1920, "height": -1})),
            with_display(json!({"x": 0, "y": 0, "width": 4_294_967_296_i64, "height": 1})),
            with_display(json!({"x": 0, "y": 0, "width": "1920", "height": 1080})),
            with_display(json!({"x": 0, "width": 1920, "height": 1080})),
            with_display(json!({"x": 2_147_483_648_i64, "y": 0, "width": 1, "height": 1})),
        ] {
            assert_eq!(WindowPosition::from_value(&bad), None, "{bad}");
        }
        // 1 台でも不正なら全体を捨てる
        let v = json!({"x": 1, "y": 2, "displays": [d, {"x": 0}]});
        assert_eq!(WindowPosition::from_value(&v), None);
        // 範囲の端は読める
        let v = json!({
            "x": i32::MIN, "y": i32::MAX,
            "displays": [{"x": i32::MIN, "y": i32::MAX, "width": u32::MAX, "height": 1}],
        });
        assert!(WindowPosition::from_value(&v).is_some());
    }
}
