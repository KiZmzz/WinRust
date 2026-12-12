//! topbar: the bar's settings window (the gear, "Bar settings" in the bar's right-click menu).
//! Soft Minimalist redesign: generous whitespace, rounded bordered cards, live taskbar preview,
//! sidebar global search/filter (especially handy for 200+ fonts), curated soft presets, and theme clipboard export/import.
//! Keys: Up/Down move, Left/Right pick in a row of choices, Enter/Space switch, Tab goes between the two sides, Ctrl+F searches, Esc clears search or closes.
use super::*;
use std::rc::Rc;

const CLASS: &str = "WinRustBarSettings"; // fg_covers() never takes it for a fullscreen app
const SIDE_W: i32 = 240; // the section list, logical px
const SEARCH_TOP: i32 = 14;
const SEARCH_H: i32 = 34;
const NAV_TOP: i32 = 60;
const NAV_H: i32 = 42;
const TOP: i32 = 82; // the first row under the section title
const ROW: i32 = 48;
const PREVIEW_H: i32 = 82; // live taskbar preview card height on theme/position pages

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Search,
    SearchClear,
    Side(usize),
    Row(usize),
    Chip(usize, usize),
}

enum Kind {
    Head,
    Radio(bool),
    Toggle(bool),
    Choice(Vec<String>, Option<usize>), // segmented chips at the right end, the current one lit
    Action,
    Danger,
}

struct Row {
    label: String,
    hint: String,
    kind: Kind,
    swatch: Option<u32>,
    confirm: bool, // a second click does it ("click again")
    act: Rc<dyn Fn(usize)>, // the chip's index for a Choice, 0 otherwise
}

impl Row {
    fn new(label: impl Into<String>, kind: Kind, act: impl Fn(usize) + 'static) -> Row {
        Row { label: label.into(), hint: String::new(), kind, swatch: None, confirm: false, act: Rc::new(act) }
    }
    fn hint(mut self, h: impl Into<String>) -> Row {
        self.hint = h.into();
        self
    }
    fn swatch(mut self, c: u32) -> Row {
        self.swatch = Some(c);
        self
    }
    fn live(&self) -> bool {
        !matches!(self.kind, Kind::Head)
    }
}

fn head(label: &str) -> Row {
    Row::new(label, Kind::Head, |_| {})
}
fn radio(label: impl Into<String>, on: bool, f: impl Fn() + 'static) -> Row {
    Row::new(label, Kind::Radio(on), move |_| f())
}
fn toggle(label: &str, on: bool, f: impl Fn() + 'static) -> Row {
    Row::new(label, Kind::Toggle(on), move |_| f())
}
fn choice<T: Copy + PartialEq + 'static>(label: &str, opts: &[(T, String)], cur: T, f: impl Fn(T) + 'static) -> Row {
    let vals: Vec<T> = opts.iter().map(|o| o.0).collect();
    Row::new(label, Kind::Choice(opts.iter().map(|o| o.1.clone()).collect(), vals.iter().position(|&v| v == cur)), move |i| {
        if let Some(&v) = vals.get(i) {
            f(v)
        }
    })
}
fn flip(o: Opt) {
    crate::set_opt(o, (crate::opt(o) == 0) as u32);
}

thread_local! {
    static WIN: Cell<HWND> = const { Cell::new(null_mut()) };
    static SEC: Cell<usize> = const { Cell::new(0) };
    static FOCUS: Cell<Option<usize>> = const { Cell::new(None) }; // the keyboard's row in the content
    static IN_SIDE: Cell<bool> = const { Cell::new(true) }; // the keyboard is in the section list
    static KEYS: Cell<bool> = const { Cell::new(false) }; // the last input was a key: the focus ring shows
    static HOVER: Cell<Option<Hit>> = const { Cell::new(None) };
    static SCROLL: Cell<i32> = const { Cell::new(0) }; // logical px
    static ARMED: Cell<bool> = const { Cell::new(false) }; // a confirm row was clicked once
    static HITS: RefCell<Vec<(RECT, Hit)>> = const { RefCell::new(Vec::new()) }; // what the last paint drew where
    static QUERY: RefCell<String> = const { RefCell::new(String::new()) }; // live search query
    static SEARCH_FOCUS: Cell<bool> = const { Cell::new(false) };
    static CARET_ON: Cell<bool> = const { Cell::new(true) }; // blinking search caret
    static STATUS_MSG: RefCell<String> = const { RefCell::new(String::new()) }; // feedback toast (copy/import theme)
}

unsafe fn set_search_focus(h: HWND, on: bool) {
    SEARCH_FOCUS.set(on);
    if on {
        CARET_ON.set(true);
        CreateCaret(h, null_mut(), 1, sc(16));
        SetTimer(h, 9, 530, None);
    } else {
        KillTimer(h, 9);
        DestroyCaret();
    }
}

fn title() -> &'static str {
    t!("Настройки панели", "Bar settings", ja: "バーの設定", pt: "Configurações da barra", zh: "任务栏设置")
}

/// (glyph, name, what it holds) of each section, in order.
fn sections() -> [(&'static str, &'static str, &'static str); 8] {
    [
        ("\u{E790}", t!("Тема и цвета", "Theme and colors", ja: "テーマと色", pt: "Tema e cores", zh: "主题与颜色"), t!("Готовый вид панели и окон и ваши цвета поверх него", "A ready-made look for the bar and windows, and your colors on top", ja: "バーとウィンドウのできあいの外観と、その上に適用する色", pt: "Uma aparência pronta para a barra e as janelas, e suas cores por cima", zh: "任务栏和窗口的现成外观，以及在其上的自定义颜色")),
        ("\u{E8F1}", t!("Сохранённые виды", "Saved looks", ja: "保存した外観", pt: "Aparências salvas", zh: "已保存的外观"), t!("Пресеты, ваши наборы и обмен через буфер обмена", "Curated soft presets, your own looks, and clipboard import/export", ja: "プリセット、マイ外観、クリップボードでの共有", pt: "Predefinições suaves, suas aparências e importar/exportar", zh: "柔和极简预设、我的外观，以及剪贴板导入导出")),
        ("\u{E740}", t!("Положение и размер", "Position and size", ja: "位置とサイズ", pt: "Posição e tamanho", zh: "位置与大小"), t!("У какого края экрана и насколько крупно", "Which edge of the screen, and how big", ja: "画面のどの端に置くか、どのくらいの大きさか", pt: "Em qual borda da tela e de que tamanho", zh: "位于屏幕哪一边，以及大小")),
        ("\u{E8A9}", t!("Кнопки на панели", "Buttons on the bar", ja: "バーのボタン", pt: "Botões na barra", zh: "任务栏按钮"), t!("Где они стоят и какие видны", "Where they sit and which are shown", ja: "ボタンの位置と表示するもの", pt: "Onde ficam e quais aparecem", zh: "按钮的位置以及显示哪些")),
        ("\u{E7F4}", t!("Окна и уведомления", "Windows and notifications", ja: "ウィンドウと通知", pt: "Janelas e notificações", zh: "窗口与通知"), t!("Как ведут себя окна, мониторы и уведомления", "How windows, monitors and notifications behave", ja: "ウィンドウ、モニター、通知の動作", pt: "Como janelas, monitores e notificações se comportam", zh: "窗口、显示器和通知的行为")),
        ("\u{E774}", t!("Язык", "Language", ja: "言語", pt: "Idioma", zh: "语言"), t!("Язык всех программ WinRust", "The language of every WinRust program", ja: "すべての WinRust プログラムの言語", pt: "O idioma de todos os programas da WinRust", zh: "所有 WinRust 程序的语言")),
        ("\u{E8D2}", t!("Шрифт", "Font", ja: "フォント", pt: "Fonte", zh: "字体"), t!("Каким шрифтом и какого размера", "Which font, and how large", ja: "フォントの種類と大きさ", pt: "Qual fonte e de que tamanho", zh: "使用哪种字体，以及多大")),
        ("\u{E777}", t!("Сброс", "Reset", ja: "リセット", pt: "Restaurar", zh: "重置"), t!("Тема, цвета, панель. Сохранённые виды останутся", "Theme, colors, bar. Saved looks stay", ja: "テーマ、色、バー。保存した外観は残ります", pt: "Tema, cores, barra. As aparências salvas permanecem", zh: "主题、颜色、任务栏。已保存的外观保留")),
    ]
}

pub(crate) fn style_name(s: i18n::style::Style) -> &'static str {
    use i18n::style::Style::*;
    match s {
        Normal => t!("Обычный", "Normal", ja: "通常", pt: "Normal", zh: "正常"),
        Terminal => t!("Терминал", "Terminal", ja: "ターミナル", pt: "Terminal", zh: "终端"),
        Dock => t!("Плавающий док", "Floating dock", ja: "フローティング ドック", pt: "Dock flutuante", zh: "悬浮停靠"),
        Tiling => t!("Тайлинг", "Tiling", ja: "タイル表示", pt: "Lado a lado", zh: "平铺"),
        Road => t!("Белая дорога", "White road", ja: "白い道", pt: "Estrada branca", zh: "白色道路"),
        Ruby => t!("Рубин", "Ruby", ja: "ルビー", pt: "Rubi", zh: "红宝石"),
        Win98 => "Windows 98",
        Win7 => "Windows 7",
    }
}

pub(crate) fn side_name(s: i18n::style::Side) -> &'static str {
    use i18n::style::Side::*;
    match s {
        Bottom => t!("Снизу", "Bottom", ja: "下", pt: "Embaixo", zh: "底部"),
        Top => t!("Сверху", "Top", ja: "上", pt: "Em cima", zh: "顶部"),
        Left => t!("Слева", "Left", ja: "左", pt: "Esquerda", zh: "左侧"),
        Right => t!("Справа", "Right", ja: "右", pt: "Direita", zh: "右侧"),
    }
}

pub(crate) fn size_name(n: u8) -> &'static str {
    match n {
        0 => t!("Маленькая", "Small", ja: "小", pt: "Pequena", zh: "小"),
        2 => t!("Большая", "Large", ja: "大", pt: "Grande", zh: "大"),
        _ => t!("Обычная", "Normal", ja: "通常", pt: "Normal", zh: "正常"),
    }
}

/// The four hiding modes of the "When to hide" row (#458).
pub(crate) fn hide_name(h: i18n::style::Hide) -> &'static str {
    use i18n::style::Hide::*;
    match h {
        Never => t!("Никогда", "Never", ja: "隠さない", pt: "Nunca", zh: "从不隐藏"),
        Fullscreen => t!("Только в полноэкранном", "Fullscreen only", ja: "全画面のみ", pt: "Somente em tela cheia", zh: "仅全屏时"),
        Away => t!("Когда курсор ушёл", "When the pointer leaves", ja: "ポインターが離れたとき", pt: "Quando o ponteiro sair", zh: "鼠标离开时"),
        Both => t!("В обоих случаях", "Both", ja: "両方", pt: "Ambos", zh: "两者都"),
    }
}

/// The lightness modes of the "Light or dark" row (#458).
pub(crate) fn mode_name(m: i18n::style::Mode) -> &'static str {
    use i18n::style::Mode::*;
    match m {
        Theme => t!("Как в теме", "As the theme", ja: "テーマのまま", pt: "Como o tema", zh: "跟随主题"),
        Light => t!("Светлая", "Light", ja: "ライト", pt: "Clara", zh: "浅色"),
        Dark => t!("Тёмная", "Dark", ja: "ダーク", pt: "Escura", zh: "深色"),
        System => t!("Как в системе", "As Windows", ja: "Windows に合わせる", pt: "Como o Windows", zh: "跟随系统"),
        Sun => t!("По солнцу", "Sunrise to sunset", ja: "日の出から日没まで", pt: "Do nascer ao pôr do sol", zh: "日出日落"),
    }
}

/// Curated Soft Minimalist palettes: (name, mode, style, [bg, line, hover, active, accent, text, dim], opacity).
fn soft_presets() -> Vec<(&'static str, i18n::style::Mode, i18n::style::Style, [u32; 7], u8)> {
    use i18n::style::{Mode, Style};
    vec![
        (
            t!("Утренний туман (светлый)", "Morning Mist (Light)", ja: "朝霧 (ライト)", pt: "Névoa Matinal (Clara)", zh: "柔和晨雾 · 浅色"),
            Mode::Light,
            Style::Normal,
            [rgb(246, 245, 241), u32::MAX, u32::MAX, u32::MAX, rgb(88, 134, 194), rgb(36, 38, 43), u32::MAX],
            92,
        ),
        (
            t!("Тёплый песок (светлый)", "Warm Sand (Light)", ja: "ウォーム サンド (ライト)", pt: "Areia Morna (Clara)", zh: "暖沙米白 · 浅色"),
            Mode::Light,
            Style::Normal,
            [rgb(247, 243, 236), u32::MAX, u32::MAX, u32::MAX, rgb(176, 128, 86), rgb(44, 38, 32), u32::MAX],
            95,
        ),
        (
            t!("Тихий сланец (тёмный)", "Calm Slate (Dark)", ja: "カーム スレート (ダーク)", pt: "Ardósia Suave (Escura)", zh: "静谧夜蓝 · 深色"),
            Mode::Dark,
            Style::Normal,
            [rgb(25, 27, 31), u32::MAX, u32::MAX, u32::MAX, rgb(110, 162, 224), rgb(238, 240, 244), u32::MAX],
            90,
        ),
        (
            t!("Матча и лес (тёмный)", "Matcha Sage (Dark)", ja: "抹茶セージ (ダーク)", pt: "Chá Verde (Escura)", zh: "抹茶森语 · 深色"),
            Mode::Dark,
            Style::Dock,
            [rgb(23, 28, 25), u32::MAX, u32::MAX, u32::MAX, rgb(116, 178, 138), rgb(234, 240, 236), u32::MAX],
            88,
        ),
    ]
}

/// Repaints the bar in the new look; `moved` = its place or size may have changed too.
pub(crate) unsafe fn relook(moved: bool) {
    let bar = BAR.load(Relaxed) as HWND;
    place(bar);
    if moved {
        bar_anim(bar);
    }
    apply_opacity(bar);
    InvalidateRect(bar, null(), 0);
}

/// Applies opaque / macOS Liquid Glass (DWM Acrylic blur) / pure translucent layered mode to a bar window.
pub(crate) unsafe fn apply_opacity(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let op = i18n::style::bar_opacity();
    let glass = op < 100 && i18n::style::bar_glass();
    let want_layered = op < 100 && !glass;

    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let is_layered = (ex & WS_EX_LAYERED) != 0;
    if want_layered != is_layered {
        let next = if want_layered { ex | WS_EX_LAYERED } else { ex & !WS_EX_LAYERED };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize);
        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }

    // DWM frame extension + Windows 10/11 Acrylic Liquid Glass backdrop
    let margins = if glass {
        windows_sys::Win32::UI::Controls::MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 }
    } else {
        windows_sys::Win32::UI::Controls::MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 0 }
    };
    let _ = windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(hwnd, &margins);
    crate::set_bar_acrylic(hwnd, glass, op);
    InvalidateRect(hwnd, null(), 0);
}

fn pct(v: impl std::fmt::Display) -> String {
    format!("{v} %")
}

/// The rows of section `s`, with what each one does.
unsafe fn rows(s: usize) -> Vec<Row> {
    use i18n::style::{self as st, ALL, PALS, Side, Theme};
    match s {
        0 => {
            let mut v = vec![head(t!("Тема", "Theme", ja: "テーマ", pt: "Tema", zh: "主题"))];
            let modes: Vec<_> = [st::Mode::Theme, st::Mode::Light, st::Mode::Dark, st::Mode::System, st::Mode::Sun].into_iter().map(|m| (m, mode_name(m).to_string())).collect();
            v.push(choice(t!("Светлая или тёмная", "Light or dark", ja: "ライト/ダーク", pt: "Clara ou escura", zh: "浅色或深色"), &modes, st::mode(), |m| {
                st::set_mode(m);
                relook(false);
            }));
            for (k, &s) in ALL.iter().enumerate() {
                v.push(radio(style_name(s), s == style(), move || {
                    st::set_style(s);
                    relook(false);
                }).swatch(PALS[k].accent).hint(if s.beta() { "BETA" } else { "" }));
            }
            v.push(head(t!("Цвета поверх темы", "Colors on top of the theme", ja: "テーマの上に適用する色", pt: "Cores sobre o tema", zh: "在主题之上的颜色")));
            let names = [
                t!("Фон", "Background", ja: "背景", pt: "Fundo", zh: "背景"),
                t!("Линии и рамки", "Lines and borders", ja: "線と枠", pt: "Linhas e bordas", zh: "线条与边框"),
                t!("Наведение", "Hover", ja: "ホバー", pt: "Passar o mouse", zh: "悬停"),
                t!("Нажатие и выбранное", "Pressed and selected", ja: "押下中と選択中", pt: "Pressionado e selecionado", zh: "按下和选中"),
                t!("Акцент", "Accent", ja: "アクセント", pt: "Destaque", zh: "强调色"),
                t!("Текст", "Text", ja: "テキスト", pt: "Texto", zh: "文本"),
                t!("Второстепенный текст", "Secondary text", ja: "補助テキスト", pt: "Texto secundário", zh: "次要文本"),
            ];
            let cur = st::custom_colors().unwrap_or([u32::MAX; 7]);
            let p = st::pal();
            let now = [p.bg, p.line, p.hover, p.active, p.accent, p.text, p.dim];
            for (i, n) in names.into_iter().enumerate() {
                let hex = st::hex(now[i]);
                let mine = if cur[i] != u32::MAX {
                    format!("{} · {hex}", t!("свой", "custom", ja: "カスタム", pt: "custom", zh: "自定义"))
                } else {
                    hex
                };
                v.push(Row::new(n, Kind::Action, move |_| pick_color(i, now[i])).swatch(now[i]).hint(mine));
            }
            v.push(Row::new(t!("Вернуть цвета темы", "Back to the theme's colors", ja: "テーマの色に戻す", pt: "Voltar às cores do tema", zh: "恢复主题颜色"), Kind::Danger, |_| {
                st::reset_custom();
                relook(false);
            }));
            v.push(head(t!("Прозрачность и стекло", "Transparency & Liquid Glass", ja: "透明度とリキッドガラス", pt: "Transparência e vidro", zh: "透明度与液态玻璃")));
            let opts: Vec<_> = [100u8, 80, 60, 40, 20, 0].into_iter().map(|v| (v, pct(v))).collect();
            v.push(choice(t!("Непрозрачность панели", "Bar opacity", ja: "バーの不透明度", pt: "Opacidade da barra", zh: "任务栏不透明度"), &opts, st::bar_opacity(), |v| {
                st::set_bar_opacity(v);
                relook(false);
            }));
            v.push(toggle(t!("Жидкое стекло (размытие фона)", "Liquid Glass blur", ja: "リキッドガラスぼかし", pt: "Vidro líquido (desfoque)", zh: "液态玻璃磨砂（仅模糊任务栏背景）"), st::bar_glass(), || {
                st::set_bar_glass(!st::bar_glass());
                relook(false);
            }));
            v
        }
        1 => {
            let list = st::themes();
            let now = Theme::current("");
            let mut v = vec![head(t!("Мягкий минимализм (пресеты)", "Soft Minimalist presets", ja: "ソフト ミニマル プリセット", pt: "Predefinições suaves", zh: "柔和极简推荐预设"))];
            for (name, m, sty, cols, op) in soft_presets() {
                let acc = cols[4];
                let same = st::mode() == m && now.style == sty && now.colors == cols && now.opacity == op;
                v.push(radio(name, same, move || {
                    st::set_mode(m);
                    Theme { name: name.into(), style: sty, colors: cols, opacity: op }.apply();
                    relook(true);
                }).swatch(acc).hint(style_name(sty)));
            }
            v.push(head(if list.is_empty() { t!("Мои виды (пока пусто)", "My saved looks (none yet)", ja: "マイ外観 (まだありません)", pt: "Minhas aparências (vazio)", zh: "我的外观（暂无）") } else { t!("Мои виды", "My saved looks", ja: "マイ外観", pt: "Minhas aparências", zh: "我的外观") }));
            for (k, th) in list.iter().enumerate() {
                let accent = if th.colors[4] != u32::MAX { th.colors[4] } else { PALS[ALL.iter().position(|&s| s == th.style).unwrap_or(0)].accent };
                let same = (th.style, th.colors, th.opacity) == (now.style, now.colors, now.opacity);
                v.push(radio(th.name.clone(), same, move || {
                    if let Some(t) = st::themes().get(k) {
                        t.apply();
                        relook(false);
                    }
                }).swatch(accent).hint(style_name(th.style)));
            }
            v.push(Row::new(t!("Запомнить то, что сейчас на экране", "Save what is on screen now", ja: "今の外観を保存", pt: "Salvar o que está na tela agora", zh: "保存当前外观"), Kind::Action, |_| {
                let mut list = st::themes();
                let name = |n: usize| tf!("Шаблон {}", "Template {}", ja: "テンプレート {}", pt: "Modelo {}", zh: "模板 {}", n);
                let n = (1..).find(|&n| !list.iter().any(|t| t.name == name(n))).unwrap_or(1);
                list.push(Theme::current(&name(n)));
                st::save_themes(&list);
                STATUS_MSG.set(t!("Внешний вид сохранён.", "Look saved.", ja: "外観を保存しました。", pt: "Aparência salva.", zh: "已保存当前外观。").into());
            }));
            v.push(head(t!("Обмен темой", "Share theme", ja: "テーマの共有", pt: "Compartilhar tema", zh: "主题导入与导出")));
            v.push(Row::new(t!("Копировать текущую тему в буфер", "Copy current theme to clipboard", ja: "現在のテーマをクリップボードにコピー", pt: "Copiar tema atual para área de transferência", zh: "导出当前主题到剪贴板"), Kind::Action, |_| {
                let line = Theme::current("WinRust").line();
                if i18n::copy_text(&line) {
                    STATUS_MSG.set(t!("Код темы скопирован в буфер обмена.", "Theme code copied to clipboard.", ja: "テーマをコピーしました。", pt: "Tema copiado.", zh: "主题配置已复制到剪贴板。").into());
                }
            }));
            v.push(Row::new(t!("Импортировать тему из буфера", "Import theme from clipboard", ja: "クリップボードからテーマをインポート", pt: "Importar tema da área de transferência", zh: "从剪贴板导入主题"), Kind::Action, |_| {
                let ok = i18n::paste_text().and_then(|s| s.lines().find_map(Theme::parse)).map(|th| {
                    th.apply();
                    let mut list = st::themes();
                    if !list.iter().any(|x| x.name == th.name) {
                        list.push(th);
                        st::save_themes(&list);
                    }
                    relook(true);
                });
                STATUS_MSG.set(if ok.is_some() {
                    t!("Тема применена и добавлена в сохранённые.", "Theme imported and applied.", ja: "テーマを適用しました。", pt: "Tema importado e aplicado.", zh: "已成功导入并应用主题。").into()
                } else {
                    t!("В буфере обмена нет корректного кода темы.", "No valid theme code found in clipboard.", ja: "有効なテーマが見つかりませんでした。", pt: "Nenhum tema válido na área de transferência.", zh: "剪贴板中未检测到有效的主题配置。").into()
                });
            }));
            if !list.is_empty() {
                v.push(head(t!("Удалить шаблон", "Delete a template", ja: "テンプレートを削除", pt: "Excluir um modelo", zh: "删除已保存模板")));
                for (k, th) in list.iter().enumerate() {
                    v.push(Row::new(th.name.clone(), Kind::Danger, move |_| {
                        let mut list = st::themes();
                        if k < list.len() {
                            list.remove(k);
                            st::save_themes(&list);
                        }
                    }).hint(style_name(th.style)));
                }
            }
            v
        }
        2 => {
            let sides: Vec<_> = [Side::Bottom, Side::Top, Side::Left, Side::Right].into_iter().map(|s| (s, side_name(s).to_string())).collect();
            let delays: Vec<_> = [500u32, 1000, 2000, 5000].into_iter().map(|ms| (ms, tf!("{} с", "{} s", ja: "{} 秒", pt: "{} s", zh: "{} 秒", ms as f32 / 1000.0))).collect();
            let sizes: Vec<_> = (0..3u8).map(|n| (n, size_name(n).to_string())).collect();
            let icons: Vec<_> = [50u8, 60, 70, 80, 90, 100].into_iter().map(|v| (v, pct(v))).collect();
            let texts: Vec<_> = [85u8, 100, 110, 125, 140].into_iter().map(|v| (v, pct(v))).collect();
            let hides: Vec<_> = [st::Hide::Never, st::Hide::Fullscreen, st::Hide::Away, st::Hide::Both].into_iter().map(|h| (h, hide_name(h).to_string())).collect();
            vec![
                head(t!("Положение", "Position", ja: "位置", pt: "Posição", zh: "位置")),
                choice(t!("Где панель", "Where the bar is", ja: "バーの位置", pt: "Onde fica a barra", zh: "任务栏位置"), &sides, st::side(), |s| {
                    st::set_side(s);
                    relook(true);
                }),
                choice(t!("Когда прятать", "When to hide", ja: "隠す条件", pt: "Quando esconder", zh: "何时隐藏"), &hides, st::hide(), |h| {
                    st::set_hide(h);
                    relook(true);
                }),
                choice(t!("Прятать, если включено, через", "When hiding is on, hide after", ja: "自動的に隠すまでの時間", pt: "Com ocultação ativa, esconder após", zh: "启用隐藏时，延迟"), &delays, match crate::opt(Opt::HideDelay) { 0 => 2000, v => v }, |ms| {
                    crate::set_opt(Opt::HideDelay, if ms == 2000 { 0 } else { ms })
                }),
                head(t!("Размер", "Size", ja: "サイズ", pt: "Tamanho", zh: "大小")),
                choice(t!("Панель", "Bar", ja: "バー", pt: "Barra", zh: "任务栏"), &sizes, st::bar_size(), |n| {
                    st::set_bar_size(n);
                    relook(true);
                }),
                choice(t!("Значки", "Icons", ja: "アイコン", pt: "Ícones", zh: "图标"), &icons, st::icon_size(), |v| {
                    st::set_icon_size(v);
                    reload_icons();
                    relook(false);
                }),
                choice(t!("Текст", "Text", ja: "文字", pt: "Texto", zh: "文字"), &texts, st::font_pct(), |v| {
                    st::set_font_pct(v);
                    relook(false);
                }),
            ]
        }
        3 => {
            let tb = |f: fn()| move || {
                f();
                relook(true);
            };
            let align = [(false, t!("По центру", "Centered", ja: "中央", pt: "Centralizado", zh: "居中 (Win11)").to_string()), (true, t!("Слева", "Left", ja: "左寄せ", pt: "Esquerda", zh: "靠左 (Win10)").to_string())];
            let start = [(false, t!("С кнопками", "With apps", ja: "アプリと一緒", pt: "Com os apps", zh: "与应用一起").to_string()), (true, t!("В углу", "In corner", ja: "隅に配置", pt: "No canto", zh: "固定在角落").to_string())];
            vec![
                head(t!("Где стоят", "Where they sit", ja: "配置", pt: "Onde ficam", zh: "位置")),
                choice(t!("Кнопки программ", "App buttons", ja: "アプリのボタン", pt: "Botões dos aplicativos", zh: "应用按钮"), &align, st::align_left(), |on| {
                    st::set_align_left(on);
                    relook(true);
                }),
                choice(t!("Кнопка Пуск", "Start button", ja: "スタート ボタン", pt: "Botão Iniciar", zh: "开始按钮"), &start, st::start_left(), |on| {
                    st::set_start_left(on);
                    relook(true);
                }),
                toggle(t!("Пуск перед поиском и задачами", "Start before Search and Task View", ja: "スタートを検索とタスク ビューの前に", pt: "Iniciar antes da Pesquisa e da Visão de Tarefas", zh: "开始按钮在搜索和任务视图之前"), crate::opt(Opt::StartFirst) != 0, tb(|| flip(Opt::StartFirst))),
                head(t!("Какие видны", "Which are shown", ja: "表示するボタン", pt: "Quais aparecem", zh: "显示哪些")),
                toggle(t!("Поиск", "Search", ja: "検索", pt: "Pesquisa", zh: "搜索"), crate::opt(Opt::NoSearch) == 0, tb(|| flip(Opt::NoSearch))),
                toggle(t!("Широкое поле поиска", "Wide search field", ja: "幅の広い検索ボックス", pt: "Campo de pesquisa largo", zh: "宽搜索框"), crate::opt(Opt::SearchPill) != 0, tb(|| flip(Opt::SearchPill))),
                toggle(t!("Представление задач", "Task View", ja: "タスク ビュー", pt: "Visão de Tarefas", zh: "任务视图"), crate::opt(Opt::NoTaskView) == 0, tb(|| flip(Opt::NoTaskView))),
                toggle(t!("Кнопки перезагрузки и выключения", "Restart and shut down buttons", ja: "再起動とシャットダウンのボタン", pt: "Botões de reiniciar e desligar", zh: "重启和关机按钮"), crate::power_shown(), tb(|| crate::set_power_shown(!crate::power_shown()))),
                toggle(t!("Баннер магазина модов в Пуске", "Mod store banner in Start", ja: "スタートの MOD ストア バナー", pt: "Faixa da loja de mods no Iniciar", zh: "开始菜单里的模组商店横幅"), crate::opt(Opt::NoStore) == 0, tb(|| flip(Opt::NoStore))),
                toggle(t!("Сенсорная клавиатура", "Touch keyboard", ja: "タッチ キーボード", pt: "Teclado virtual", zh: "触摸键盘"), crate::opt(Opt::Keyboard) != 0, tb(|| flip(Opt::Keyboard))),
                toggle(t!("Шестерёнка", "Settings gear", ja: "設定の歯車", pt: "Engrenagem", zh: "设置齿轮"), crate::opt(Opt::NoGear) == 0, tb(|| flip(Opt::NoGear))).hint(t!("есть и по ПКМ на панели", "also on right-click", ja: "バーの右クリックでも開けます", pt: "também no botão direito", zh: "右键任务栏也可打开")),
                head(t!("Виджеты", "Widgets", ja: "ウィジェット", pt: "Widgets", zh: "小组件")),
                toggle(t!("Загрузка процессора", "Processor load", ja: "CPU 使用率", pt: "Uso do processador", zh: "处理器占用"), crate::opt(Opt::CpuWidget) != 0, tb(|| {
                    flip(Opt::CpuWidget);
                    crate::widgets::poll();
                })),
                toggle(t!("Занятая память", "Memory in use", ja: "メモリ使用率", pt: "Memória em uso", zh: "内存占用"), crate::opt(Opt::MemWidget) != 0, tb(|| {
                    flip(Opt::MemWidget);
                    crate::widgets::poll();
                })),
            ]
        }
        4 => vec![
            head(t!("Окна", "Windows", ja: "ウィンドウ", pt: "Janelas", zh: "窗口")),
            toggle(t!("Прилипают к краям экрана и друг к другу", "Snap to screen edges and to each other", ja: "画面の端やほかのウィンドウに吸着", pt: "Grudam nas bordas da tela e umas nas outras", zh: "吸附到屏幕边缘和其他窗口"), crate::stick(), || crate::set_stick(!crate::stick())),
            Row::new(t!("Разложить открытые окна плиткой", "Tile the open windows", ja: "開いているウィンドウを並べて表示", pt: "Organizar as janelas abertas lado a lado", zh: "平铺打开的窗口"), Kind::Action, |_| {
                DestroyWindow(WIN.get());
                tile_windows();
            })
            .hint("Ctrl+Alt+T"),
            head(t!("Несколько мониторов", "Several monitors", ja: "複数のモニター", pt: "Vários monitores", zh: "多显示器")),
            toggle(t!("Панель на каждом мониторе", "A bar on every monitor", ja: "すべてのモニターにバー", pt: "Uma barra em cada monitor", zh: "每个显示器都有任务栏"), second::enabled(), || {
                second::set_enabled(!second::enabled());
                relook(true);
            }),
            toggle(t!("Панель каждого монитора: только его окна", "Each bar shows only its monitor's windows", ja: "各モニターのバーはそのモニターのウィンドウだけ", pt: "Cada barra mostra só as janelas do seu monitor", zh: "每个任务栏只显示本显示器的窗口"), crate::opt(Opt::OwnMonitor) != 0, || flip(Opt::OwnMonitor)),
            toggle(t!("Alt+Tab показывает окна только своего монитора", "Alt+Tab shows only the windows of its monitor", ja: "Alt+Tab はそのモニターのウィンドウだけを表示", pt: "Alt+Tab mostra só as janelas do próprio monitor", zh: "Alt+Tab 只显示本显示器上的窗口"), st::alttab_per_monitor(), || st::set_alttab_per_monitor(!st::alttab_per_monitor())),
            toggle(t!("Клик по кнопке с несколькими окнами показывает превью", "Clicking a button with several windows shows previews", ja: "複数ウィンドウのボタンをクリックするとプレビュー", pt: "Clicar num botão com várias janelas mostra miniaturas", zh: "点击多窗口按钮时显示预览"), crate::opt(Opt::ClickPreview) != 0, || flip(Opt::ClickPreview)),
            toggle(t!("PrtSc снимает выбранную область", "PrtSc captures a region", ja: "PrtSc で範囲を切り取る", pt: "PrtSc captura uma região", zh: "PrtSc 截取所选区域"), crate::opt(Opt::PrtScRegion) != 0, || flip(Opt::PrtScRegion)),
            toggle(t!("Крупные карточки Alt+Tab", "Large Alt+Tab cards", ja: "Alt+Tab のカードを大きく", pt: "Cartões grandes no Alt+Tab", zh: "Alt+Tab 大卡片"), crate::opt(Opt::BigAltTab) != 0, || flip(Opt::BigAltTab)),
            toggle(t!("Alt+Tab: выбор окна мышью при наведении", "Alt+Tab: hovering picks a window", ja: "Alt+Tab: ポインターを重ねて選択", pt: "Alt+Tab: passar o mouse seleciona", zh: "Alt+Tab：鼠标悬停即选中"), crate::opt(Opt::NoAltHover) == 0, || flip(Opt::NoAltHover)),
            head(t!("Уведомления", "Notifications", ja: "通知", pt: "Notificações", zh: "通知")),
            toggle(t!("Всплывают у часов (без Проводника)", "Pop up by the clock (without Explorer)", ja: "時計のそばに表示 (エクスプローラーなし)", pt: "Aparecem perto do relógio (sem o Explorer)", zh: "在时钟旁弹出（无资源管理器时）"), crate::opt(Opt::NoToasts) == 0, || flip(Opt::NoToasts)),
        ],
        5 => {
            use i18n::Lang::*;
            let mut v = vec![head(t!("Язык всех программ WinRust", "The language of every WinRust program", ja: "すべての WinRust プログラムの言語", pt: "O idioma de todos os programas da WinRust", zh: "所有 WinRust 程序的语言"))];
            v.extend([En, Ru, Ja, Pt, Zh, Cs].into_iter().map(|l| {
                radio(l.name(), l == lang!(), move || {
                    i18n::set_lang(l);
                    InvalidateRect(BAR.load(Relaxed) as HWND, null(), 0);
                })
            }));
            v
        }
        6 => {
            let cur = st::custom_font();
            let mut v = vec![head(t!("Шрифт", "Font family", ja: "フォント", pt: "Família da fonte", zh: "字体"))];
            v.push(radio(t!("Как в теме", "As the theme", ja: "テーマのまま", pt: "Como o tema", zh: "跟随主题"), cur.is_none(), || {
                st::set_custom_font(None);
                relook(false);
            }));
            for name in st::installed_fonts() {
                let n = name.clone();
                v.push(radio(name.clone(), cur.as_deref() == Some(name.as_str()), move || {
                    st::set_custom_font(Some(&n));
                    relook(false);
                }));
            }
            v
        }
        _ => vec![
            head(t!("По умолчанию", "Defaults", ja: "既定値", pt: "Padrões", zh: "默认值")),
            Row {
                confirm: true,
                ..Row::new(t!("Сбросить всё по умолчанию", "Reset everything to defaults", ja: "すべて初期設定に戻す", pt: "Restaurar tudo ao padrão", zh: "将所有设置恢复默认"), Kind::Danger, |_| {
                    i18n::style::reset_all();
                    crate::OPTS.iter().for_each(|o| crate::set_opt(o.0, 0));
                    relook(true);
                })
            },
        ],
    }
}

/// Active rows: either filtered across all sections (when searching) or the selected section.
unsafe fn visible_rows() -> Vec<Row> {
    let q = QUERY.with_borrow(|q| q.trim().to_lowercase());
    if q.is_empty() {
        return rows(SEC.get());
    }
    let secs = sections();
    let mut out = Vec::new();
    for (si, (_, sname, _)) in secs.iter().enumerate() {
        let mut matched: Vec<Row> = rows(si).into_iter().filter(|r| r.live() && (r.label.to_lowercase().contains(&q) || r.hint.to_lowercase().contains(&q))).collect();
        if !matched.is_empty() {
            out.push(head(sname));
            out.append(&mut matched);
        }
    }
    if out.is_empty() {
        out.push(head(t!("Ничего не найдено", "No matching settings", ja: "一致する設定はありません", pt: "Nenhuma configuração encontrada", zh: "未找到匹配的设置项")));
    }
    out
}

fn has_preview() -> bool {
    QUERY.with_borrow(|q| q.trim().is_empty()) && matches!(SEC.get(), 0 | 2)
}

fn list_start_y() -> i32 {
    if has_preview() { TOP + PREVIEW_H + 14 } else { TOP }
}

unsafe fn pick_color(i: usize, now: u32) {
    use windows_sys::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
    static CUST: std::sync::Mutex<[u32; 16]> = std::sync::Mutex::new([0xFFFFFF; 16]);
    let mut cust = CUST.lock().unwrap();
    let mut cc: CHOOSECOLORW = zeroed();
    cc.lStructSize = size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = WIN.get();
    cc.rgbResult = now;
    cc.lpCustColors = cust.as_mut_ptr();
    cc.Flags = CC_RGBINIT | CC_FULLOPEN;
    if ChooseColorW(&mut cc) != 0 {
        i18n::style::set_custom_color(i, Some(cc.rgbResult));
        relook(false);
    }
}

fn step(live: &[bool], from: Option<usize>, down: bool) -> Option<usize> {
    let mut i = from;
    loop {
        i = match (i, down) {
            (None, true) => Some(0),
            (None, false) => live.len().checked_sub(1),
            (Some(k), true) => (k + 1 < live.len()).then_some(k + 1),
            (Some(k), false) => k.checked_sub(1),
        };
        match i {
            None => return from.or_else(|| live.iter().position(|&l| l)),
            Some(k) if live[k] => return Some(k),
            _ => {}
        }
    }
}

fn max_scroll_from(start: i32, n: usize, h: i32) -> i32 {
    (start + ROW * n as i32 + 28 - h).max(0)
}

#[cfg(test)]
fn max_scroll(n: usize, h: i32) -> i32 {
    max_scroll_from(TOP, n, h)
}

fn keep_visible(now: i32, i: usize, h: i32) -> i32 {
    let (t, b) = (ROW * i as i32, TOP + ROW * (i as i32 + 1) + 12);
    now.min(t).max(b - h)
}

pub(crate) unsafe fn bar_settings() {
    let w = WIN.get();
    if !w.is_null() && IsWindow(w) != 0 {
        if IsIconic(w) != 0 {
            ShowWindow(w, SW_RESTORE);
        }
        SetForegroundWindow(w);
        return;
    }
    fly::close();
    let (hi, class) = (GetModuleHandleW(null()), wide(CLASS));
    let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, hIcon: LoadIconW(hi, 1 as _), hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..zeroed() };
    RegisterClassW(&wc);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(BAR.load(Relaxed) as HWND, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    let a = mi.rcWork;
    let (ww, wh) = (sc(920).min(a.right - a.left), sc(650).min(a.bottom - a.top));
    (SEC.set(0), FOCUS.set(None), IN_SIDE.set(true), SCROLL.set(0), ARMED.set(false), HOVER.set(None), SEARCH_FOCUS.set(false));
    QUERY.set(String::new());
    STATUS_MSG.set(String::new());
    let h = CreateWindowExW(0, class.as_ptr(), wide(title()).as_ptr(), WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX, a.left + (a.right - a.left - ww) / 2, a.top + (a.bottom - a.top - wh) / 2, ww, wh, null_mut(), null_mut(), hi, null());
    if h.is_null() {
        return;
    }
    WIN.set(h);
    frame(h);
    ShowWindow(h, SW_SHOW);
    SetForegroundWindow(h);
}

unsafe fn frame(h: HWND) {
    let p = pal();
    let set = |attr: u32, v: u32| windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(h, attr, &v as *const u32 as _, 4);
    set(20, !i18n::style::light() as u32);
    set(35, mix(p.bg, p.text, 0.025));
    set(36, p.text);
    set(34, i18n::style::card_border());
    set(33, if style().square() { 1 } else { 2 });
}

unsafe fn content_h(h: HWND) -> i32 {
    let mut rc: RECT = zeroed();
    GetClientRect(h, &mut rc);
    (rc.bottom as f32 / SCALE.get()) as i32
}

unsafe fn goto(h: HWND, s: usize) {
    SEARCH_FOCUS.set(false);
    QUERY.set(String::new());
    STATUS_MSG.set(String::new());
    if s != SEC.get() {
        (SEC.set(s), FOCUS.set(None), SCROLL.set(0), ARMED.set(false));
    }
    InvalidateRect(h, null(), 0);
}

unsafe fn activate(h: HWND, i: usize, opt: Option<usize>) {
    let Some(r) = visible_rows().into_iter().nth(i).filter(Row::live) else { return };
    let armed = ARMED.replace(false);
    if r.confirm && !armed {
        ARMED.set(true);
    } else if opt.is_some() || !matches!(r.kind, Kind::Choice(..)) {
        (r.act)(opt.unwrap_or(0));
    }
    if IsWindow(h) == 0 {
        return;
    }
    SetWindowTextW(h, wide(title()).as_ptr());
    frame(h);
    InvalidateRect(h, null(), 0);
}

unsafe fn key(h: HWND, vk: u16) {
    // Ctrl+F focuses search bar
    if vk == b'F' as u16 && GetKeyState(VK_CONTROL as i32) < 0 {
        set_search_focus(h, true);
        InvalidateRect(h, null(), 0);
        return;
    }
    if SEARCH_FOCUS.get() {
        match vk {
            VK_ESCAPE => {
                if QUERY.with_borrow(|q| !q.is_empty()) {
                    QUERY.set(String::new());
                    SCROLL.set(0);
                } else {
                    set_search_focus(h, false);
                }
                InvalidateRect(h, null(), 0);
            }
            VK_RETURN | VK_DOWN => {
                set_search_focus(h, false);
                IN_SIDE.set(false);
                FOCUS.set(None);
                InvalidateRect(h, null(), 0);
            }
            _ => {}
        }
        return;
    }
    let rs = visible_rows();
    let live: Vec<bool> = rs.iter().map(Row::live).collect();
    let n = sections().len();
    FOCUS.set(FOCUS.get().filter(|&i| i < live.len()));
    KEYS.set(true);
    match vk {
        VK_ESCAPE => {
            if QUERY.with_borrow(|q| !q.is_empty()) {
                QUERY.set(String::new());
                SCROLL.set(0);
                InvalidateRect(h, null(), 0);
                return;
            }
            DestroyWindow(h);
            return;
        }
        VK_TAB => IN_SIDE.set(!IN_SIDE.get()),
        VK_UP | VK_DOWN if IN_SIDE.get() => goto(h, if vk == VK_UP { SEC.get().saturating_sub(1) } else { (SEC.get() + 1).min(n - 1) }),
        VK_RIGHT | VK_RETURN if IN_SIDE.get() => IN_SIDE.set(false),
        VK_UP | VK_DOWN | VK_HOME | VK_END if !IN_SIDE.get() => {
            let to = match vk {
                VK_HOME => step(&live, None, true),
                VK_END => step(&live, None, false),
                _ => step(&live, FOCUS.get(), vk == VK_DOWN),
            };
            FOCUS.set(to);
        }
        VK_LEFT | VK_RIGHT if !IN_SIDE.get() => match FOCUS.get().and_then(|i| rs.get(i).map(|r| (i, &r.kind))) {
            Some((i, Kind::Choice(o, cur))) => {
                let c = cur.unwrap_or(0);
                let to = if vk == VK_LEFT { c.saturating_sub(1) } else { (c + 1).min(o.len() - 1) };
                if Some(to) != *cur {
                    activate(h, i, Some(to));
                }
            }
            _ if vk == VK_LEFT => IN_SIDE.set(true),
            _ => {}
        },
        VK_RETURN | VK_SPACE if !IN_SIDE.get() => {
            if let Some(i) = FOCUS.get() {
                activate(h, i, None);
            }
        }
        _ => return,
    }
    if !IN_SIDE.get() {
        FOCUS.set(FOCUS.get().or_else(|| step(&live, None, true)));
        if let Some(i) = FOCUS.get() {
            SCROLL.set(keep_visible(SCROLL.get(), i, content_h(h)));
        }
    }
    InvalidateRect(h, null(), 0);
}

/// Checks search buttons and chips first so rows never steal clicks from them (#458 #2).
unsafe fn hit(x: i32, y: i32) -> Option<Hit> {
    HITS.with_borrow(|v| {
        let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        v.iter()
            .rev()
            .find(|(r, h)| matches!(h, Hit::SearchClear | Hit::Chip(..)) && inside(r))
            .or_else(|| v.iter().rev().find(|(r, _)| inside(r)))
            .map(|&(_, h)| h)
    })
}

/// Soft bordered card with optional subtle shadow on light surfaces.
unsafe fn soft_card(dc: HDC, r: RECT, fill_c: u32, border_c: u32, rad: i32) {
    if i18n::style::light() && !style().square() {
        fill(dc, RECT { top: r.top + sc(2), bottom: r.bottom + sc(3), ..r }, mix(pal().bg, pal().dim, 0.12), rad + sc(2));
    }
    fill(dc, r, border_c, rad);
    fill(dc, RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 }, fill_c, (rad - 2).max(0));
}

/// Live miniature taskbar preview drawn at the top of Theme and Position pages.
unsafe fn draw_preview(dc: HDC, box_r: RECT, f_small: HFONT) {
    let p = pal();
    let light = i18n::style::light();
    let wall = if light { mix(p.bg, p.accent, 0.16) } else { mix(p.bg, p.accent, 0.22) };
    soft_card(dc, box_r, wall, i18n::style::card_border(), rr(28));
    // subtle decorative soft horizon pill inside the mini desktop
    let inner = RECT { left: box_r.left + sc(10), top: box_r.top + sc(8), right: box_r.right - sc(10), bottom: box_r.bottom - sc(8) };
    let op = i18n::style::bar_opacity() as f32 / 100.0;
    let bar_c = mix(wall, p.bg, op);
    let side = i18n::style::side();
    let is_dock = style() == Style::Dock && side == i18n::style::Side::Bottom;
    let bar_r = match side {
        i18n::style::Side::Top => RECT { bottom: inner.top + sc(24), ..inner },
        i18n::style::Side::Left => RECT { right: inner.left + sc(28), ..inner },
        i18n::style::Side::Right => RECT { left: inner.right - sc(28), ..inner },
        i18n::style::Side::Bottom => {
            if is_dock {
                let mw = ((inner.right - inner.left) * 2 / 3).max(sc(180));
                let cx = (inner.left + inner.right) / 2;
                RECT { left: cx - mw / 2, top: inner.bottom - sc(24), right: cx + mw / 2, bottom: inner.bottom - sc(2) }
            } else {
                RECT { top: inner.bottom - sc(24), ..inner }
            }
        }
    };
    fill(dc, bar_r, p.line, if is_dock { rr(20) } else { rr(12) });
    fill(dc, RECT { left: bar_r.left + 1, top: bar_r.top + 1, right: bar_r.right - 1, bottom: bar_r.bottom - 1 }, bar_c, if is_dock { rr(18) } else { rr(10) });

    // Mini icons inside the mock bar
    let vert = matches!(side, i18n::style::Side::Left | i18n::style::Side::Right);
    let sz = sc(10);
    if vert {
        let cx = (bar_r.left + bar_r.right) / 2;
        for k in 0..4 {
            let y = bar_r.top + sc(8) + k * sc(13);
            let c = if k == 0 { p.accent } else if k == 1 { mix(p.text, p.accent, 0.4) } else { p.dim };
            fill(dc, RECT { left: cx - sz / 2, top: y, right: cx + sz / 2, bottom: y + sz }, c, rr(5));
        }
    } else {
        let cy = (bar_r.top + bar_r.bottom) / 2;
        let left_align = i18n::style::align_left();
        let x0 = if left_align { bar_r.left + sc(14) } else { (bar_r.left + bar_r.right) / 2 - sc(38) };
        for k in 0..5 {
            let x = x0 + k * sc(16);
            let c = if k == 0 { p.accent } else if k == 2 { mix(p.text, p.accent, 0.35) } else { mix(p.dim, p.text, 0.3) };
            fill(dc, RECT { left: x, top: cy - sz / 2, right: x + sz, bottom: cy + sz / 2 }, c, rr(5));
            if k == 2 {
                fill(dc, RECT { left: x + sc(1), top: bar_r.bottom - sc(4), right: x + sz - sc(1), bottom: bar_r.bottom - sc(2) }, p.accent, sc(2));
            }
        }
        // mini clock on the right
        SelectObject(dc, f_small);
        text(dc, "12:00", RECT { left: bar_r.right - sc(44), top: bar_r.top, right: bar_r.right - sc(8), bottom: bar_r.bottom }, p.text, DT_RIGHT);
    }

    // Caption tag inside preview
    let tag = format!("{} · {}%", style_name(style()), i18n::style::bar_opacity());
    SelectObject(dc, f_small);
    let (tw, _) = text_size(dc, f_small, &tag);
    let tag_r = if side == i18n::style::Side::Top {
        RECT { left: inner.left + sc(4), top: inner.bottom - sc(22), right: inner.left + sc(20) + tw, bottom: inner.bottom - sc(2) }
    } else {
        RECT { left: inner.left + sc(4), top: inner.top + sc(2), right: inner.left + sc(20) + tw, bottom: inner.top + sc(22) }
    };
    fill(dc, tag_r, card(), rr(18));
    text(dc, &tag, tag_r, p.dim, DT_CENTER);
}

unsafe fn paint(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let wdc = BeginPaint(h, &mut ps);
    let mut cr: RECT = zeroed();
    GetClientRect(h, &mut cr);
    let (cw, ch) = (cr.right, cr.bottom);
    let (dc, bmp) = (CreateCompatibleDC(wdc), CreateCompatibleBitmap(wdc, cw, ch));
    let old = SelectObject(dc, bmp);
    SetBkMode(dc, TRANSPARENT as i32);
    let p = pal();
    let card_c = card();
    let border_c = i18n::style::card_border();
    let side = mix(p.bg, p.text, if i18n::style::light() { 0.028 } else { 0.025 });
    let sep = mix(card_c, p.text, 0.08);
    let hover_c = mix(card_c, p.text, 0.045);
    let (face, gface) = (wide(ui_face()), wide(winrust_common::style::icon_face()));
    let font = |f: &[u16], px: i32, wt: i32| CreateFontW(-sc(px * crate::font_pct() / 100), 0, 0, 0, wt, 0, 0, 0, 1, 0, 0, 5, 0, f.as_ptr());
    let (f_body, f_title, f_small, f_head, f_glyph) = (font(&face, 14, 400), font(&face, 24, 600), font(&face, 12, 400), font(&face, 12, 600), font(&gface, 15, 400));
    let of = SelectObject(dc, f_body);
    let hov = HOVER.get();
    let keys = KEYS.get();
    let ring = |r: RECT, rad: i32| {
        fill(dc, r, p.accent, rad);
        fill(dc, RECT { left: r.left + sc(2), top: r.top + sc(2), right: r.right - sc(2), bottom: r.bottom - sc(2) }, card_c, (rad - sc(4)).max(0));
    };
    let mut hits = Vec::new();
    fill(dc, cr, p.bg, 0);
    winrust_common::style::backdrop(dc, RECT { left: sc(SIDE_W), ..cr }, SCALE.get());
    fill(dc, RECT { right: sc(SIDE_W), ..cr }, side, 0);
    fill(dc, RECT { left: sc(SIDE_W), right: sc(SIDE_W) + 1, ..cr }, border_c, 0);

    // Search box in sidebar
    let sr = RECT { left: sc(14), top: sc(SEARCH_TOP), right: sc(SIDE_W - 14), bottom: sc(SEARCH_TOP + SEARCH_H) };
    let sf = SEARCH_FOCUS.get();
    soft_card(dc, sr, card_c, if sf { p.accent } else if hov == Some(Hit::Search) { mix(border_c, p.accent, 0.4) } else { border_c }, rr(34));
    SelectObject(dc, f_glyph);
    text(dc, "\u{E721}", RECT { left: sr.left + sc(10), right: sr.left + sc(30), ..sr }, if sf { p.accent } else { p.dim }, DT_CENTER);
    let q = QUERY.with_borrow(|q| q.clone());
    SelectObject(dc, f_small);
    let mut caret_x = sr.left + sc(32);
    if q.is_empty() {
        text(dc, t!("Поиск настроек и шрифтов…", "Search settings & fonts…", ja: "設定とフォントを検索…", pt: "Buscar ajustes e fontes…", zh: "搜索设置或字体…"), RECT { left: sr.left + sc(32), right: sr.right - sc(12), ..sr }, p.dim, DT_LEFT);
    } else {
        text(dc, &q, RECT { left: sr.left + sc(32), right: sr.right - sc(30), ..sr }, p.text, DT_LEFT);
        let (tw, _) = text_size(dc, f_small, &q);
        caret_x = (sr.left + sc(32) + tw + sc(1)).min(sr.right - sc(32));
        let xr = RECT { left: sr.right - sc(28), top: sr.top + sc(4), right: sr.right - sc(4), bottom: sr.bottom - sc(4) };
        if hov == Some(Hit::SearchClear) {
            fill(dc, xr, hover_c, rr(24));
        }
        SelectObject(dc, f_glyph);
        text(dc, "\u{E711}", xr, p.dim, DT_CENTER);
        hits.push((xr, Hit::SearchClear));
    }
    if sf {
        let cy0 = sr.top + sc(8);
        let cy1 = sr.bottom - sc(8);
        if CARET_ON.get() {
            fill(dc, RECT { left: caret_x, top: cy0, right: caret_x + sc(2).max(2), bottom: cy1 }, p.accent, 0);
        }
        SetCaretPos(caret_x, cy0);
    }
    hits.push((sr, Hit::Search));

    // Section navigation list
    let secs = sections();
    let searching = !q.trim().is_empty();
    for (i, (glyph, name, _)) in secs.iter().enumerate() {
        let r = RECT { left: sc(14), top: sc(NAV_TOP + NAV_H * i as i32), right: sc(SIDE_W - 14), bottom: sc(NAV_TOP + NAV_H * (i as i32 + 1) - 4) };
        let sel = !searching && i == SEC.get();
        if sel {
            soft_card(dc, r, card_c, border_c, rr(22));
            fill(dc, RECT { left: r.left + sc(4), top: r.top + sc(10), right: r.left + sc(7), bottom: r.bottom - sc(10) }, p.accent, sc(4));
        } else if hov == Some(Hit::Side(i)) {
            fill(dc, r, mix(side, p.text, 0.05), rr(22));
        }
        if sel && keys && IN_SIDE.get() {
            fill(dc, RECT { top: r.bottom - sc(2), left: r.left + sc(12), right: r.right - sc(12), bottom: r.bottom }, p.accent, sc(2));
        }
        SelectObject(dc, f_glyph);
        text(dc, glyph, RECT { left: r.left + sc(14), right: r.left + sc(38), ..r }, if sel { p.accent } else { p.dim }, DT_CENTER);
        SelectObject(dc, f_body);
        text(dc, name, RECT { left: r.left + sc(44), right: r.right - sc(10), ..r }, if sel { p.text } else { mix(p.dim, p.text, 0.55) }, DT_LEFT);
        hits.push((r, Hit::Side(i)));
    }

    // Content header
    let (cl, crt) = (sc(SIDE_W + 34), cw - sc(34));
    let (head_title, head_sub) = if searching {
        (t!("Результаты поиска", "Search results", ja: "検索結果", pt: "Resultados da busca", zh: "搜索结果"), t!("Нажмите на любую строку или Esc, чтобы сбросить фильтр", "Click any setting below or press Esc to clear the filter", ja: "設定をクリックするか Esc で検索を終了します", pt: "Clique em qualquer item ou pressione Esc para limpar", zh: "点击下方任意项立即生效，按 Esc 清除搜索"))
    } else {
        let (_, name, sub) = secs[SEC.get().min(secs.len() - 1)];
        (name, sub)
    };
    SelectObject(dc, f_title);
    text(dc, head_title, RECT { left: cl, top: sc(16), right: crt, bottom: sc(50) }, p.text, DT_LEFT);
    let status = STATUS_MSG.with_borrow(|s| s.clone());
    SelectObject(dc, f_small);
    if !status.is_empty() {
        text(dc, &status, RECT { left: cl, top: sc(50), right: crt, bottom: sc(70) }, p.accent, DT_LEFT);
    } else {
        text(dc, head_sub, RECT { left: cl, top: sc(50), right: crt, bottom: sc(70) }, p.dim, DT_LEFT);
    }

    let rs = visible_rows();
    let start_y = list_start_y();
    let ch_log = (ch as f32 / SCALE.get()) as i32;
    let max_s = max_scroll_from(start_y, rs.len(), ch_log);
    let scroll = SCROLL.get().min(max_s);
    SCROLL.set(scroll);
    let saved = SaveDC(dc);
    IntersectClipRect(dc, sc(SIDE_W) + 1, sc(TOP - 6), cw, ch);

    if has_preview() {
        let pr = RECT { left: cl, top: sc(TOP - scroll), right: crt, bottom: sc(TOP + PREVIEW_H - scroll) };
        if pr.bottom >= 0 && pr.top <= ch {
            draw_preview(dc, pr, f_small);
        }
    }

    let y_of = |i: usize| sc(start_y + ROW * i as i32 - scroll);
    // One soft bordered card behind each contiguous run of live rows
    let mut i = 0;
    while i < rs.len() {
        if !rs[i].live() {
            i += 1;
            continue;
        }
        let s = i;
        while i < rs.len() && rs[i].live() {
            i += 1;
        }
        soft_card(dc, RECT { left: cl, top: y_of(s), right: crt, bottom: y_of(i) }, card_c, border_c, rr(26));
    }

    for (i, r) in rs.iter().enumerate() {
        let rc = RECT { left: cl, top: y_of(i), right: crt, bottom: y_of(i + 1) };
        if rc.bottom < 0 || rc.top > ch {
            continue;
        }
        if let Kind::Head = r.kind {
            SelectObject(dc, f_head);
            text(dc, &r.label, RECT { left: cl + sc(6), top: rc.bottom - sc(30), right: crt, bottom: rc.bottom - sc(8) }, p.dim, DT_LEFT);
            continue;
        }
        if i > 0 && rs[i - 1].live() {
            fill(dc, RECT { left: cl + sc(18), top: rc.top, right: crt - sc(18), bottom: rc.top + 1 }, sep, 0);
        }
        let focused = keys && !IN_SIDE.get() && FOCUS.get() == Some(i);
        let inner = RECT { left: rc.left + sc(6), top: rc.top + sc(4), right: rc.right - sc(6), bottom: rc.bottom - sc(4) };
        if focused {
            ring(inner, rr(18));
        }
        if hov == Some(Hit::Row(i)) && !matches!(r.kind, Kind::Choice(..)) {
            fill(dc, if focused { RECT { left: inner.left + sc(2), top: inner.top + sc(2), right: inner.right - sc(2), bottom: inner.bottom - sc(2) } } else { inner }, hover_c, rr(16));
        }
        let (mut lx, mut rx) = (rc.left + sc(18), rc.right - sc(18));
        let cy = (rc.top + rc.bottom) / 2;
        if let Some(c) = r.swatch {
            let d = sc(10);
            fill(dc, RECT { left: lx, top: cy - d, right: lx + 2 * d, bottom: cy + d }, border_c, 2 * d);
            fill(dc, RECT { left: lx + 1, top: cy - d + 1, right: lx + 2 * d - 1, bottom: cy + d - 1 }, c, 2 * d);
            lx += sc(32);
        }
        let mut label_c = p.text;
        match &r.kind {
            Kind::Radio(on) => {
                let d = sc(9);
                fill(dc, RECT { left: rx - 2 * d, top: cy - d, right: rx, bottom: cy + d }, if *on { p.accent } else { mix(card_c, p.text, 0.28) }, 2 * d);
                if *on {
                    fill(dc, RECT { left: rx - d - sc(4), top: cy - sc(4), right: rx - d + sc(4), bottom: cy + sc(4) }, on_accent(), sc(8));
                    label_c = p.accent;
                } else {
                    fill(dc, RECT { left: rx - 2 * d + sc(2), top: cy - d + sc(2), right: rx - sc(2), bottom: cy + d - sc(2) }, card_c, 2 * d);
                }
                rx -= sc(32);
            }
            Kind::Toggle(on) => {
                let (w, th) = (sc(44), sc(24));
                let tr = RECT { left: rx - w, top: cy - th / 2, right: rx, bottom: cy - th / 2 + th };
                fill(dc, tr, if *on { p.accent } else { mix(card_c, p.text, 0.16) }, th);
                let k = th - sc(6);
                let kx = if *on { tr.right - k - sc(3) } else { tr.left + sc(3) };
                fill(dc, RECT { left: kx, top: tr.top + sc(3), right: kx + k, bottom: tr.top + sc(3) + k }, if *on { on_accent() } else { rgb(255, 255, 255) }, k);
                rx -= w + sc(16);
            }
            Kind::Choice(opts, cur) => {
                SelectObject(dc, f_small);
                let ws: Vec<i32> = opts.iter().map(|o| (text_size(dc, f_small, o).0 + sc(20)).max(sc(44))).collect();
                let total_w = ws.iter().sum::<i32>() + sc(3) * (ws.len() as i32 - 1).max(0);
                let pill_h = sc(28);
                // Soft segmented track pill behind all choices
                let track = RECT { left: rx - total_w - sc(6), top: cy - pill_h / 2 - sc(3), right: rx, bottom: cy + pill_h / 2 + sc(3) };
                fill(dc, track, mix(card_c, p.text, if i18n::style::light() { 0.045 } else { 0.055 }), rr(32));
                let mut x = track.left + sc(3);
                for (k, o) in opts.iter().enumerate() {
                    let pr = RECT { left: x, top: cy - pill_h / 2, right: x + ws[k], bottom: cy + pill_h / 2 };
                    let on = *cur == Some(k);
                    if on {
                        fill(dc, pr, p.accent, rr(26));
                    } else if hov == Some(Hit::Chip(i, k)) {
                        fill(dc, pr, mix(card_c, p.text, 0.10), rr(26));
                    }
                    text(dc, o, pr, if on { on_accent() } else { p.text }, DT_CENTER);
                    hits.push((pr, Hit::Chip(i, k)));
                    x += ws[k] + sc(3);
                }
                rx = track.left - sc(14);
            }
            Kind::Action => {
                SelectObject(dc, f_glyph);
                text(dc, "\u{E76C}", RECT { left: rx - sc(16), right: rx, ..rc }, p.dim, DT_RIGHT);
                rx -= sc(26);
            }
            Kind::Danger => label_c = i18n::style::BAD,
            Kind::Head => {}
        }
        let hint = if r.confirm && ARMED.get() { t!("Нажмите ещё раз, чтобы подтвердить", "Click again to confirm", ja: "もう一度クリックして確定", pt: "Clique de novo para confirmar", zh: "再次点击以确认") } else { r.hint.as_str() };
        let mut hint_w = 0;
        if !hint.is_empty() {
            SelectObject(dc, f_small);
            hint_w = text_size(dc, f_small, hint).0.min((rx - lx) / 2);
            text(dc, hint, RECT { left: rx - hint_w, right: rx, ..rc }, if hint == "BETA" { i18n::style::BAD } else if r.confirm { i18n::style::BAD } else { p.dim }, DT_RIGHT);
            hint_w += sc(14);
        }
        SelectObject(dc, f_body);
        text(dc, &r.label, RECT { left: lx, right: rx - hint_w, ..rc }, label_c, DT_LEFT);
        hits.push((rc, Hit::Row(i)));
    }
    RestoreDC(dc, saved);

    // Thin soft floating scrollbar thumb
    if max_s > 0 {
        let vh = (ch - sc(TOP)).max(1);
        let total = (ch_log + max_s).max(1);
        let th = (vh * ch_log / total).max(sc(32));
        let ty = sc(TOP) + (vh - th) * scroll / max_s;
        fill(dc, RECT { left: cw - sc(12), top: ty, right: cw - sc(7), bottom: ty + th }, mix(p.bg, p.dim, 0.5), sc(6));
    }

    let top = sc(TOP - 6);
    hits.retain(|(r, h)| matches!(h, Hit::Side(_) | Hit::Search | Hit::SearchClear) || r.bottom > top);
    HITS.set(hits);
    BitBlt(wdc, 0, 0, cw, ch, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    for f in [f_body, f_title, f_small, f_head, f_glyph] {
        DeleteObject(f);
    }
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(h, &ps);
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16 & 0xFFFF) as i16 as i32);
    match msg {
        WM_PAINT => paint(h),
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            InvalidateRect(h, null(), 0);
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp as *mut MINMAXINFO);
            mm.ptMinTrackSize = POINT { x: sc(680), y: sc(460) };
        }
        WM_MOUSEMOVE => {
            let mut te = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut te);
            let now = hit(x, y);
            if HOVER.replace(now) != now {
                InvalidateRect(h, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            if HOVER.replace(None).is_some() {
                InvalidateRect(h, null(), 0);
            }
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
            if HOVER.get() == Some(Hit::Search) {
                SetCursor(LoadCursorW(null_mut(), IDC_IBEAM));
                return 1;
            }
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_TIMER if wp == 9 => {
            if SEARCH_FOCUS.get() {
                CARET_ON.set(!CARET_ON.get());
                InvalidateRect(h, null(), 0);
            } else {
                KillTimer(h, 9);
            }
        }
        0x02E0 => {
            // WM_DPICHANGED: keep settings window crisp when dragged across multi-DPI monitors
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            InvalidateRect(h, null(), 0);
        }
        WM_LBUTTONDOWN => {
            KEYS.set(false);
            STATUS_MSG.set(String::new());
            match hit(x, y) {
                Some(Hit::Search) => {
                    set_search_focus(h, true);
                    InvalidateRect(h, null(), 0);
                }
                Some(Hit::SearchClear) => {
                    QUERY.set(String::new());
                    SCROLL.set(0);
                    set_search_focus(h, true);
                    InvalidateRect(h, null(), 0);
                }
                Some(Hit::Side(s)) => {
                    set_search_focus(h, false);
                    IN_SIDE.set(true);
                    goto(h, s);
                }
                Some(Hit::Row(i)) => {
                    set_search_focus(h, false);
                    (IN_SIDE.set(false), FOCUS.set(Some(i)));
                    activate(h, i, None);
                }
                Some(Hit::Chip(i, k)) => {
                    set_search_focus(h, false);
                    (IN_SIDE.set(false), FOCUS.set(Some(i)));
                    activate(h, i, Some(k));
                }
                None => {
                    set_search_focus(h, false);
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        WM_MOUSEWHEEL => {
            let d = (wp >> 16) as i16 as i32;
            SCROLL.set((SCROLL.get() - d * ROW / 120 * 2).max(0));
            HOVER.set(None);
            InvalidateRect(h, null(), 0);
        }
        WM_CHAR => {
            let c = wp as u32;
            if SEARCH_FOCUS.get() || (c >= 32 && c != 127 && SEC.get() == 6) {
                if !SEARCH_FOCUS.get() {
                    set_search_focus(h, true);
                } else {
                    CARET_ON.set(true);
                }
                if c == 8 {
                    QUERY.with_borrow_mut(|q| {
                        q.pop();
                    });
                } else if let Some(ch) = char::from_u32(c).filter(|_| c >= 32) {
                    QUERY.with_borrow_mut(|q| {
                        if q.chars().count() < 40 {
                            q.push(ch);
                        }
                    });
                }
                SCROLL.set(0);
                FOCUS.set(None);
                InvalidateRect(h, null(), 0);
            }
        }
        WM_KEYDOWN => key(h, wp as u16),
        WM_DESTROY => {
            KillTimer(h, 9);
            DestroyCaret();
            WIN.set(null_mut());
            HITS.set(Vec::new());
        }
        m if m == i18n::style::msg() => {
            i18n::style::reload();
            SetWindowTextW(h, wide(title()).as_ptr());
            frame(h);
            InvalidateRect(h, null(), 0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_skip_captions_and_stop_at_the_ends() {
        let live = [false, true, true, false, true];
        assert_eq!(step(&live, None, true), Some(1));
        assert_eq!(step(&live, Some(2), true), Some(4));
        assert_eq!(step(&live, Some(4), true), Some(4));
        assert_eq!(step(&live, Some(1), false), Some(1));
        assert_eq!(step(&live, None, false), Some(4));
        assert_eq!(step(&[false], None, true), None);
    }

    #[test]
    fn scrolling_keeps_the_focused_row_in_view() {
        assert_eq!(max_scroll(3, 600), 0);
        assert_eq!(max_scroll(20, 600), TOP + ROW * 20 + 28 - 600);
        assert_eq!(keep_visible(0, 2, 600), 0);
        let s = keep_visible(0, 19, 600);
        assert!(TOP + ROW * 20 - s <= 600 && s > 0);
        assert_eq!(keep_visible(s, 0, 600), 0);
    }

    #[test]
    fn every_section_has_a_title_and_rows() {
        assert_eq!(title(), "Настройки панели");
        for s in 0..sections().len() {
            assert!(unsafe { rows(s) }.iter().any(Row::live), "section {s} has nothing to change");
        }
    }
}
