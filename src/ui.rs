use super::*;
use editor::*;
use eframe::egui::{
    self, pos2, vec2, Button, CentralPanel, Color32, ColorImage, ComboBox, DragValue, Key, Pos2,
    Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions,
    TopBottomPanel, Ui, Vec2, ViewportBuilder, ViewportCommand, Visuals,
};
use output::Frame;
use std::collections::HashMap;
use windows_sys::Win32::UI::Controls::Dialogs::*;

fn browse_folder() -> Result<Option<String>> {
    unsafe {
        use windows::Win32::{System::Com::*, UI::Shell::*};
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if dialog.Show(None).is_err() {
            return Ok(None);
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let value = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(value?))
    }
}
pub fn file(save: Option<&Path>) -> Option<PathBuf> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        if let Some(path) = save {
            let name = wide(path);
            if name.len() <= buf.len() {
                buf[..name.len()].copy_from_slice(&name)
            }
        }
        let types = wide(if save.is_some() {
            "PNG\0*.png\0JPEG\0*.jpg;*.jpeg\0Bitmap\0*.bmp\0"
        } else {
            "Images\0*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif;*.tiff;*.ico\0All files\0*.*\0"
        });
        let (index, extension) = match save.map(output::ext).as_deref() {
            Some("jpg" | "jpeg") => (2, "jpg"),
            Some("bmp") => (3, "bmp"),
            _ => (1, "png"),
        };
        let default = wide(extension);
        let mut info = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as _,
            hwndOwner: GetActiveWindow(),
            lpstrFilter: types.as_ptr(),
            lpstrFile: buf.as_mut_ptr(),
            nMaxFile: buf.len() as _,
            lpstrDefExt: default.as_ptr(),
            nFilterIndex: index,
            Flags: OFN_EXPLORER
                | OFN_NOCHANGEDIR
                | OFN_PATHMUSTEXIST
                | if save.is_some() {
                    OFN_OVERWRITEPROMPT
                } else {
                    OFN_FILEMUSTEXIST
                },
            ..Default::default()
        };
        let ok = if save.is_some() {
            GetSaveFileNameW(&mut info)
        } else {
            GetOpenFileNameW(&mut info)
        };
        if ok == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &buf[..buf.iter().position(|&x| x == 0)?],
        )))
    }
}
fn print(f: &Frame) -> Result<()> {
    unsafe {
        use windows_sys::Win32::Storage::Xps::*;
        let mut dialog = PRINTDLGW {
            lStructSize: size_of::<PRINTDLGW>() as _,
            hwndOwner: GetActiveWindow(),
            Flags: PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS,
            nCopies: 1,
            ..Default::default()
        };
        if PrintDlgW(&mut dialog) == 0 {
            return Ok(());
        }
        let dc = dialog.hDC;
        let w = GetDeviceCaps(dc, HORZRES as i32);
        let h = GetDeviceCaps(dc, VERTRES as i32);
        let scale = (w as f32 / f.w as f32).min(h as f32 / f.h as f32);
        let name = wide("SnapTool");
        let doc = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as _,
            lpszDocName: name.as_ptr(),
            ..Default::default()
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: f.w as _,
                biHeight: -(f.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        SetStretchBltMode(dc, HALFTONE);
        let ok = StartDocW(dc, &doc) > 0
            && StartPage(dc) > 0
            && StretchDIBits(
                dc,
                0,
                0,
                (f.w as f32 * scale) as _,
                (f.h as f32 * scale) as _,
                0,
                0,
                f.w as _,
                f.h as _,
                f.data.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            ) > 0
            && EndPage(dc) > 0
            && EndDoc(dc) > 0;
        if !ok {
            AbortDoc(dc);
        }
        DeleteDC(dc);
        GlobalFree(dialog.hDevMode);
        GlobalFree(dialog.hDevNames);
        ensure!(ok, "Printing failed");
        Ok(())
    }
}
fn drag(paths: &[PathBuf]) -> Result<()> {
    unsafe {
        use windows::{
            core::PCWSTR,
            Win32::{
                System::{Com::IDataObject, Ole::DROPEFFECT_COPY},
                UI::Shell::*,
            },
        };
        let mut ids = Vec::new();
        let result = (|| {
            for path in paths {
                let mut id = null_mut();
                SHParseDisplayName(PCWSTR(wide(path).as_ptr()), None, &mut id, 0, None)?;
                ids.push(id as *const _);
            }
            SHCreateShellItemArrayFromIDLists(&ids)
        })();
        for id in ids {
            windows::Win32::System::Com::CoTaskMemFree(Some(id.cast()))
        }
        let item = result?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
        Ok(())
    }
}
fn edited_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let supported = matches!(output::ext(path).as_str(), "jpg" | "jpeg" | "bmp" | "png");
    let suffix = if stem.to_ascii_lowercase().ends_with("_edited") {
        ""
    } else {
        "_edited"
    };
    let extension = if supported {
        path.extension().unwrap().to_string_lossy()
    } else {
        "png".into()
    };
    path.with_file_name(format!("{stem}{suffix}.{extension}"))
}
#[test]
fn edited_copies_keep_the_format() {
    for (name, edited) in [
        ("file.JPG", "file_edited.JPG"),
        ("file_edited.bmp", "file_edited.bmp"),
        ("file_EDITED.png", "file_EDITED.png"),
        ("file.gif", "file_edited.png"),
    ] {
        assert_eq!(edited_path(Path::new(name)), Path::new(edited));
    }
}
fn recycle(paths: &[PathBuf]) -> Result<()> {
    unsafe {
        use windows_sys::Win32::UI::Shell::*;
        let mut src: Vec<u16> = paths.iter().flat_map(wide).collect();
        if src.is_empty() {
            return Ok(());
        }
        src.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: GetActiveWindow(),
            wFunc: FO_DELETE,
            pFrom: src.as_ptr(),
            fFlags: FOF_ALLOWUNDO as _,
            ..Default::default()
        };
        ensure!(
            SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0,
            "Delete cancelled"
        );
        Ok(())
    }
}
pub fn run(path: Option<PathBuf>) -> Result<()> {
    let _busy = tray::busy_guard();
    unsafe { windows::Win32::System::Ole::OleInitialize(None)? }
    let settings = load()?;
    let (app, title, size): (Box<dyn eframe::App>, _, _) = match path {
        None => (
            Box::new(Preferences {
                settings,
                listen: None,
                status: String::new(),
                start: tray::startup(),
                mics: record::microphones().unwrap_or_default(),
            }),
            "SnapTool settings",
            [720., 710.],
        ),
        Some(path) => (
            Box::new(Editor::new(settings, path)?),
            "SnapTool editor",
            [1190., 800.],
        ),
    };
    let mut viewport = ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([530., 390.]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../snaptool.ico")) {
        viewport = viewport.with_icon(icon)
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(Visuals::dark());
            Ok(app)
        }),
    )
    .map_err(|e| anyhow::anyhow!(e.to_string()))
}
fn choice(ui: &mut Ui, v: &mut Settings, k: &str, items: &[&str]) {
    let mut x = v.txt(k).to_owned();
    ComboBox::from_id_salt(k)
        .selected_text(&x)
        .width(104.)
        .show_ui(ui, |ui| {
            for &item in items {
                ui.selectable_value(&mut x, item.to_owned(), item);
            }
        });
    v[k] = x.into()
}
fn toggle(ui: &mut Ui, v: &mut Settings, k: &str, label: &str) {
    let mut on = v.on(k);
    if ui.checkbox(&mut on, label).changed() {
        v[k] = on.into()
    }
}
fn number(ui: &mut Ui, v: &mut Settings, k: &str, a: i32, b: i32) {
    let mut n = v.num(k, a, b);
    if ui.add(DragValue::new(&mut n).range(a..=b)).changed() {
        v[k] = n.into()
    }
}
fn field(ui: &mut Ui, v: &mut Settings, k: &str) {
    let mut x = v.txt(k).to_owned();
    if ui.text_edit_singleline(&mut x).changed() {
        v[k] = x.into()
    }
}
fn pretty(k: &str) -> String {
    let mut out = String::new();
    for c in k.chars() {
        if !out.is_empty() && c.is_uppercase() {
            out.push(' ');
            out.push(c.to_ascii_lowercase())
        } else {
            out.push(c)
        }
    }
    out
}
struct Preferences {
    settings: Settings,
    listen: Option<String>,
    status: String,
    start: bool,
    mics: Vec<(String, String)>,
}
impl Preferences {
    fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for k in tray::KEYS {
            let key = self.settings.txt(k);
            if key.is_empty() {
                continue;
            }
            let pair = tray::hotkey(key).context(format!("Invalid hotkey: {key}"))?;
            ensure!(seen.insert(pair), "Duplicate hotkey");
            ensure!(
                pair.0 != MOD_NOREPEAT
                    || (112..=135).contains(&pair.1)
                    || pair.1 == 44
                    || pair.1 == 19
                    || pair.1 == VK_SCROLL as u32
                    || pair.1 == VK_INSERT as u32,
                "Add Ctrl, Alt, Shift or Win to {key}"
            );
            unsafe {
                ensure!(
                    RegisterHotKey(null_mut(), 88, pair.0, pair.1) != 0,
                    "{key} is already in use"
                );
                UnregisterHotKey(null_mut(), 88);
            }
        }
        Ok(())
    }
    fn apply(&mut self) -> Result<()> {
        self.validate()?;
        save(&self.settings)?;
        if self.start != tray::startup() {
            tray::set_startup(self.start)?
        }
        Ok(())
    }
}
impl eframe::App for Preferences {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(k) = self.listen.clone().filter(|_| ctx.input(|i| i.focused)) {
            ctx.request_repaint_after(Duration::from_millis(20));
            let down = |v: u16| unsafe { GetAsyncKeyState(v as i32) < 0 };
            for key in 8..=VK_OEM_7 {
                if !down(key) {
                    continue;
                }
                let modified = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                    .into_iter()
                    .any(down);
                let name = match key {
                    VK_DELETE | VK_BACK if !modified => {
                        self.settings[&k] = "".into();
                        self.listen = None;
                        self.status = self
                            .validate()
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or_default();
                        break;
                    }
                    VK_ESCAPE if !modified => {
                        self.listen = None;
                        break;
                    }
                    VK_BACK => "Back".into(),
                    VK_DELETE => "Delete".into(),
                    VK_ESCAPE => "Escape".into(),
                    VK_SCROLL => "Scroll".into(),
                    VK_PAUSE => "Pause".into(),
                    VK_INSERT => "Insert".into(),
                    VK_PRIOR => "PageUp".into(),
                    VK_NEXT => "PageDown".into(),
                    VK_HOME => "Home".into(),
                    VK_END => "End".into(),
                    VK_LEFT => "Left".into(),
                    VK_UP => "Up".into(),
                    VK_RIGHT => "Right".into(),
                    VK_DOWN => "Down".into(),
                    VK_NUMPAD0..=VK_NUMPAD9 => format!("NumPad{}", key - VK_NUMPAD0),
                    VK_MULTIPLY => "Multiply".into(),
                    VK_ADD => "Add".into(),
                    VK_SUBTRACT => "Subtract".into(),
                    VK_DIVIDE => "Divide".into(),
                    VK_DECIMAL => "Decimal".into(),
                    VK_OEM_PLUS => "OemPlus".into(),
                    VK_OEM_MINUS => "OemMinus".into(),
                    VK_OEM_COMMA => "OemComma".into(),
                    VK_OEM_PERIOD => "OemPeriod".into(),
                    VK_OEM_1 => "OemSemicolon".into(),
                    VK_OEM_2 => "OemQuestion".into(),
                    VK_OEM_3 => "OemTilde".into(),
                    VK_OEM_4 => "OemOpenBrackets".into(),
                    VK_OEM_5 => "OemPipe".into(),
                    VK_OEM_6 => "OemCloseBrackets".into(),
                    VK_OEM_7 => "OemQuotes".into(),
                    VK_SNAPSHOT => "PrintScreen".into(),
                    VK_SPACE => "Space".into(),
                    VK_RETURN => "Enter".into(),
                    VK_TAB => "Tab".into(),
                    48..=57 | 65..=90 => (key as u8 as char).to_string(),
                    112..=135 => format!("F{}", key - 111),
                    _ => continue,
                };
                let mut text = String::new();
                for (v, m) in [
                    (VK_CONTROL, "Ctrl+"),
                    (VK_SHIFT, "Shift+"),
                    (VK_MENU, "Alt+"),
                    (VK_LWIN, "Win+"),
                ] {
                    if down(v) || v == VK_LWIN && down(VK_RWIN) {
                        text.push_str(m)
                    }
                }
                text.push_str(&name);
                self.settings[&k] = text.into();
                self.status = self
                    .validate()
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or_default();
                self.listen = None;
                break;
            }
        }
        TopBottomPanel::bottom("actions").show(ctx, |ui| {
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if ui.button("Save settings").clicked() {
                    match self.apply() {
                        Ok(()) => ctx.send_viewport_cmd(ViewportCommand::Close),
                        Err(e) => self.status = e.to_string(),
                    }
                }
                if ui.button("Cancel").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close)
                }
                if ui.button("Check for updates").clicked() {
                    unsafe {
                        let h = FindWindowW(wide("SnapTool.Rust.Tray").as_ptr(), null());
                        if !h.is_null() {
                            PostMessageW(h, WM_COMMAND, 11, 0);
                            self.status = "Checking in tray…".into()
                        } else {
                            shell(update::PAGE)
                        }
                    }
                }
                ui.label(&self.status);
            });
            ui.add_space(6.);
        });
        CentralPanel::default().show(ctx,|ui|{
 ui.heading(format!("SnapTool    {}",update::VERSION));ui.separator();
 ScrollArea::vertical().show(ui,|ui|{
 let s=&mut self.settings;
 ui.heading("Shortcuts");for k in tray::KEYS{ui.horizontal(|ui|{ui.label(pretty(k));field(ui,s,k);if ui.button(if self.listen.as_deref()==Some(k){"Press keys…"}else{"Record keys"}).clicked(){self.listen=Some(k.into())}
 if ui.button("Clear").clicked(){s[k]="".into();self.listen=None;self.status.clear()}});}
 ui.checkbox(&mut self.start,"Start with Windows");
 let sections=[("General","TrayClickAction TrayDoubleClickAction CopyToClipboard AutoSave OpenEditorAfterCapture ShowNotification BurstSeconds BurstMax"),("Saving","SaveFolder FileNameTemplate ImageFormat JpegQuality"),("Editor","DefaultTool EditorSaveOverwrites ConfirmCloseUnsaved RememberLastToolStyle ShowRecentStrip RecentStripCount CopyOnRecentSelect"),("Capture overlay","ShowMagnifier OverlayAccentColor OverlayDimPercent"),("Scrolling capture","ScrollMode ScrollToTopFirst ScrollMaxFrames ScrollMaxHeight ScrollSettleMs"),("Screen recording","RecordFolder RecordFps RecordShowCursor RecordSystemAudio RecordMicrophone RecordMicrophoneId"),("Updates","CheckForUpdates InstallUpdatesAutomatically")];
 for(title,keys) in sections{
 ui.separator();ui.heading(title);
 for k in keys.split_whitespace(){ui.horizontal(|ui|{
 let name=pretty(k);if s[k].is_boolean(){toggle(ui,s,k,&name);return}
 ui.label(name);
 match k{
 "TrayClickAction"|"TrayDoubleClickAction"=>choice(ui,s,k,&tray::ACTIONS),
 "DefaultTool"=>choice(ui,s,k,&TOOLS),"ImageFormat"=>choice(ui,s,k,&["png","jpg"]),
 "ScrollMode"=>choice(ui,s,k,&["Manual","Auto"]),
 "RecordMicrophoneId"=>{let mut id=s.txt(k).to_string();let label=self.mics.iter().find(|(x,_)|x==&id).map(|(_,l)|l.as_str()).unwrap_or("System default");
 ComboBox::from_id_salt(k).selected_text(label).show_ui(ui,|ui|{
 ui.selectable_value(&mut id,String::new(),"System default");for(x,l)in &self.mics{ui.selectable_value(&mut id,x.clone(),l);}});s[k]=id.into()},
 "RecordFps"=>number(ui,s,k,5,60),"JpegQuality"=>number(ui,s,k,10,100),"BurstSeconds"=>number(ui,s,k,0,120),"BurstMax"=>number(ui,s,k,2,30),
 "RecentStripCount"=>number(ui,s,k,1,300),"OverlayDimPercent"=>number(ui,s,k,0,90),"ScrollMaxFrames"=>number(ui,s,k,2,500),"ScrollMaxHeight"=>number(ui,s,k,1000,60000),"ScrollSettleMs"=>number(ui,s,k,30,3000),
 "SaveFolder"|"RecordFolder"=>{field(ui,s,k);if ui.button("Browse…").clicked(){match browse_folder(){Ok(Some(path))=>s[k]=path.into(),Err(e)=>self.status=e.to_string(),_=>{}}}},
 "FileNameTemplate"=>{field(ui,s,k);if let Ok(path)=output::preview(s,false){ui.label(path.file_name().unwrap_or_default().to_string_lossy().as_ref());}},
 _=>field(ui,s,k)
 }
 });}
 }
 });});
    }
}

struct Editor {
    settings: Settings,
    path: PathBuf,
    h: History,
    tool: String,
    selected: Option<usize>,
    drawing: Option<(usize, Pos2)>,
    crop: Option<Mark>,
    typing: bool,
    focus: bool,
    fill: bool,
    texture: Option<TextureHandle>,
    zoom: f32,
    fitted_zoom: f32,
    resize: Option<[u32; 2]>,
    dirty: bool,
    status: String,
    gallery: Vec<PathBuf>,
    anchor: Option<PathBuf>,
    recent: Vec<PathBuf>,
    refreshed: Option<Instant>,
    thumbs: HashMap<PathBuf, TextureHandle>,
    strip: bool,
}
impl Editor {
    fn new(s: Settings, path: PathBuf) -> Result<Self> {
        let h = History::new(Frame::open(&path)?);
        let strip = s.on("ShowRecentStrip");
        let tool = s.txt("DefaultTool").to_owned();
        Ok(Self {
            settings: s,
            path,
            h,
            tool,
            selected: None,
            drawing: None,
            crop: None,
            typing: false,
            focus: false,
            fill: false,
            texture: None,
            zoom: 0.,
            fitted_zoom: 1.,
            resize: None,
            dirty: false,
            status: String::new(),
            gallery: vec![],
            anchor: None,
            recent: vec![],
            refreshed: None,
            thumbs: HashMap::new(),
            strip,
        })
    }
    fn choose(&mut self, tool: &str) {
        self.gallery.clear();
        self.tool = tool.into();
        self.selected = None;
        self.typing = false;
        self.crop = None;
        self.fill = false;
    }
    fn change(&mut self) {
        self.texture = None;
        self.dirty = true;
    }
    fn can_leave(&mut self) -> bool {
        if !self.dirty || !self.settings.on("ConfirmCloseUnsaved") {
            return true;
        }
        let answer = unsafe {
            MessageBoxW(
                GetActiveWindow(),
                wide("Save your changes to this image?").as_ptr(),
                wide("SnapTool").as_ptr(),
                MB_YESNOCANCEL | MB_ICONQUESTION,
            )
        };
        match answer {
            IDNO => true,
            IDYES => {
                let result = self.write(false);
                self.result(result);
                !self.dirty // Save As cancellation or a write error keeps the document open.
            }
            _ => false,
        }
    }
    fn open(&mut self, p: PathBuf, recent: bool) -> Result<()> {
        let unchanged = recent && self.path == p && !self.dirty;
        if !unchanged && !self.can_leave() {
            return Ok(());
        }
        let copy = recent && self.settings.on("CopyOnRecentSelect");
        if unchanged && !copy {
            return Ok(());
        }
        let f = Frame::open(&p)?;
        self.status = if copy {
            match f.copy(null_mut()) {
                Ok(()) => "Copied to clipboard".into(),
                Err(e) => format!("Copy failed: {e}"),
            }
        } else {
            String::new()
        };
        if unchanged {
            return Ok(());
        }
        self.gallery.clear();
        self.anchor = None;
        self.h = History::new(f);
        self.path = p;
        self.texture = None;
        self.selected = None;
        self.crop = None;
        self.typing = false;
        self.dirty = false;
        self.zoom = 0.;
        Ok(())
    }
    fn copy(&mut self) -> Result<()> {
        self.h.doc.flatten().copy(null_mut())?;
        self.status = "Copied".into();
        Ok(())
    }
    fn write(&mut self, ask: bool) -> Result<()> {
        let mut path = self.path.clone();
        if ask || path.as_os_str().is_empty() {
            if path.as_os_str().is_empty() {
                path = crate::output::next(&self.settings, false)?
            }
            let Some(p) = file(Some(&path)) else {
                return Ok(());
            };
            path = p
        } else if !self.settings.on("EditorSaveOverwrites")
            || !matches!(output::ext(&path).as_str(), "jpg" | "jpeg" | "png" | "bmp")
        {
            path = edited_path(&path)
        }
        ensure!(
            matches!(output::ext(&path).as_str(), "jpg" | "jpeg" | "bmp" | "png"),
            "Choose a PNG, JPEG or BMP filename"
        );
        self.h
            .doc
            .flatten()
            .write(&path, self.settings.num("JpegQuality", 10, 100) as u8, None)?;
        self.thumbs.remove(&path);
        self.path = path;
        self.status = "Saved".into();
        self.dirty = false;
        self.refreshed = None;
        Ok(())
    }
    fn undo(&mut self, redo: bool) {
        self.h.undo(redo);
        self.change();
        self.selected = None;
        self.crop = None;
        self.typing = false
    }
    fn apply_crop(&mut self) -> Result<()> {
        if let Some(m) = self.crop.take() {
            self.h.checkpoint();
            self.h.doc.crop(m.bounds())?;
            self.choose("Select");
            self.change();
            self.zoom = 0.
        }
        Ok(())
    }
    fn result(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.status = format!("{e:#}")
        }
    }
    fn step(&mut self, older: bool) -> Result<()> {
        let n = self
            .recent
            .iter()
            .position(|p| p == &self.path)
            .map_or(
                Some(0),
                |i| if older { Some(i + 1) } else { i.checked_sub(1) },
            );
        if let Some(p) = n.and_then(|index| self.recent.get(index)) {
            self.open(p.clone(), true)?
        }
        Ok(())
    }
    fn shortcuts(&mut self, ctx: &egui::Context) -> Result<()> {
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        if self.typing {
            if key(Key::Escape) || ctrl && key(Key::Enter) {
                self.typing = false
            }
            return Ok(());
        }
        if ctx.wants_keyboard_input() {
            return Ok(());
        }
        if !self.gallery.is_empty() {
            if key(Key::Delete) {
                return self.remove_recent();
            }
            if ctrl && key(Key::A) {
                self.gallery.clone_from(&self.recent);
                return Ok(());
            }
            if key(Key::Escape) {
                self.gallery.clear();
                return Ok(());
            }
        }
        if ctrl {
            if key(Key::S) {
                self.write(ctx.input(|i| i.modifiers.shift))?
            }
            if key(Key::Plus) || key(Key::Equals) {
                self.zoom_by(1.25);
            }
            if key(Key::Minus) {
                self.zoom_by(0.8);
            }
            if key(Key::P) {
                print(&self.h.doc.flatten())?
            }
            if key(Key::Z) {
                self.undo(ctx.input(|i| i.modifiers.shift))
            }
            if key(Key::Y) {
                self.undo(true)
            }
            if key(Key::Num0) {
                self.zoom = 0.
            }
            if key(Key::Num1) {
                self.zoom = 1.
            }
            if key(Key::R) {
                self.resize = Some([self.h.doc.base.w, self.h.doc.base.h])
            }
            if key(Key::O) {
                if let Some(p) = file(None) {
                    self.open(p, false)?
                }
            }
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
            || ctrl && key(Key::C)
        {
            self.copy()?
        }
        if key(Key::F12) {
            self.write(true)?
        }
        if key(Key::PageUp) {
            self.step(false)?
        }
        if key(Key::PageDown) {
            self.step(true)?
        }
        if key(Key::Escape) {
            self.choose("Select");
            self.resize = None
        }
        if key(Key::Enter) {
            self.apply_crop()?
        }
        if !ctrl {
            for tool in TOOLS {
                if Key::from_name(self.settings["ToolShortcuts"].txt(tool)).is_some_and(key) {
                    self.choose(tool)
                }
            }
        }
        if key(Key::Delete) || key(Key::Backspace) {
            if let Some(i) = self.selected.take() {
                self.h.checkpoint();
                self.h.doc.marks.remove(i);
                self.change()
            } else {
                self.crop = None
            }
        }
        let dir = vec2(
            (key(Key::ArrowRight) as i32 - key(Key::ArrowLeft) as i32) as f32,
            (key(Key::ArrowDown) as i32 - key(Key::ArrowUp) as i32) as f32,
        );
        let dir = dir
            * if ctx.input(|i| i.modifiers.shift) {
                10.
            } else {
                1.
            };
        if dir != Vec2::ZERO {
            if let Some(m) = &mut self.crop {
                m.translate(dir)
            } else if let Some(i) = self.selected {
                self.h.checkpoint();
                self.h.doc.marks[i].translate(dir);
                self.change()
            }
        }
        Ok(())
    }
    fn style(&mut self, ui: &mut Ui) {
        let tool = self
            .selected
            .map(|i| self.h.doc.marks[i].tool.clone())
            .unwrap_or_else(|| self.tool.clone());
        if self.tool == "Crop" {
            if ui.button("Apply crop   Enter").clicked() {
                let r = self.apply_crop();
                self.result(r)
            }
            ui.label("Drag a box and adjust the handles.");
            return;
        }
        if tool == "Select" {
            ui.label("Select an object to move, resize or change its style.");
            return;
        }
        let old = self
            .selected
            .map(|i| self.h.doc.marks[i].style.clone())
            .unwrap_or_else(|| self.settings["ToolDefaults"][&tool].clone());
        let mut v = old.clone();
        ui.horizontal_wrapped(|ui| {
            if tool == "Blur" {
                ui.label("Pixel size");
                number(ui, &mut v, "BlurBlock", 2, 100);
                return;
            }
            ui.selectable_value(&mut self.fill, false, "Color");
            ui.selectable_value(&mut self.fill, true, "Fill");
            let key = if self.fill { "Fill" } else { "Color" };
            if self.fill && ui.button("×").on_hover_text("No fill").clicked() {
                v[key] = Settings::Null
            }
            if let Some(palette) = self.settings["Palette"].as_array() {
                for c in palette {
                    let [r, g, b, _] = color(c.as_str().unwrap_or(""));
                    if ui
                        .add(
                            Button::new(if c == &v[key] { "•" } else { " " })
                                .min_size(vec2(19., 19.))
                                .fill(Color32::from_rgb(r, g, b)),
                        )
                        .clicked()
                    {
                        v[key] = c.clone()
                    }
                }
            }
            if !matches!(tool.as_str(), "Text" | "Highlight") {
                ui.label("Width");
                number(ui, &mut v, "Width", 0, 80)
            }
            match tool.as_str() {
                "Arrow" | "Line" => {
                    for k in ["StartCap", "EndCap"] {
                        ui.label(if k == "StartCap" { "Start" } else { "End" });
                        choice(ui, &mut v, k, &["None", "Arrow", "Dot", "Square"])
                    }
                    toggle(ui, &mut v, "Dashed", "Dashed")
                }
                "Highlight" | "Rectangle" => {
                    choice(ui, &mut v, "Shape", &["Rectangle", "Rounded", "Ellipse"]);
                    if tool == "Rectangle" {
                        toggle(ui, &mut v, "Dashed", "Dashed")
                    }
                }
                "Text" | "Callout" => {
                    ui.label("Size");
                    number(ui, &mut v, "FontSize", 5, 250);
                    toggle(ui, &mut v, "Bold", "Bold");
                    if self.selected.is_some() && ui.button("Edit text").clicked() {
                        self.typing = true;
                        self.focus = true
                    }
                }
                _ => {}
            }
        });
        if old != v {
            if let Some(i) = self.selected {
                self.h.checkpoint();
                self.h.doc.marks[i].style = v.clone();
                self.change()
            }
            self.settings["ToolDefaults"][&tool] = v.clone();
            if self.settings.on("RememberLastToolStyle") {
                let r = load().and_then(|mut s| {
                    s["ToolDefaults"][&tool] = v;
                    save(&s)
                });
                self.result(r)
            }
        }
    }
    fn zoom_by(&mut self, factor: f32) {
        let current = if self.zoom > 0. {
            self.zoom
        } else {
            self.fitted_zoom
        };
        self.zoom = (current * factor).clamp(0.01, 16.);
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, t) in [
                "Open", "Save", "Save as", "Copy", "Print", "Undo", "Redo", "Resize", "Fit",
                "100%", "Zoom out", "Zoom in",
            ]
            .iter()
            .enumerate()
            {
                if ui.button(*t).clicked() {
                    let r = match i {
                        0 => {
                            if let Some(p) = file(None) {
                                self.open(p, false)
                            } else {
                                Ok(())
                            }
                        }
                        1 | 2 => self.write(i == 2),
                        3 => self.copy(),
                        4 => print(&self.h.doc.flatten()),
                        _ => {
                            match i {
                                5 | 6 => self.undo(i == 6),
                                7 => self.resize = Some([self.h.doc.base.w, self.h.doc.base.h]),
                                8 => self.zoom = 0.,
                                9 => self.zoom = 1.,
                                10 => self.zoom_by(0.8),
                                _ => self.zoom_by(1.25),
                            }
                            Ok(())
                        }
                    };
                    self.result(r)
                }
            }
            ui.separator();
            if ui.button("Settings").clicked() {
                unsafe {
                    let h = FindWindowW(wide("SnapTool.Rust.Tray").as_ptr(), null());
                    if h.is_null() {
                        self.result(child("--settings"))
                    } else {
                        PostMessageW(h, WM_COMMAND, 8, 0);
                    }
                }
            }
            for tool in TOOLS {
                if ui
                    .selectable_label(self.tool == tool, tool)
                    .on_hover_text(self.settings["ToolShortcuts"].txt(tool))
                    .clicked()
                {
                    self.choose(tool)
                }
            }
        });
        ui.separator();
        self.style(ui);
        if self.typing {
            if let Some(i) = self.selected {
                ui.horizontal(|ui| {
                    let response = ui.add(
                        TextEdit::multiline(&mut self.h.doc.marks[i].text)
                            .desired_rows(2)
                            .desired_width(500.),
                    );
                    if self.focus {
                        response.request_focus();
                        self.focus = false
                    }
                    if response.changed() {
                        self.change()
                    }
                    if ui.button("Done   Ctrl+Enter").clicked() {
                        self.typing = false
                    }
                });
            }
        }
    }
    fn remove_recent(&mut self) -> Result<()> {
        let files: Vec<_> = self
            .recent
            .iter()
            .filter(|p| self.gallery.contains(p))
            .cloned()
            .collect();
        recycle(&files)?;
        self.gallery.clear();
        self.anchor = None;
        self.refreshed = None;
        Ok(())
    }
    fn timeline(&mut self, ui: &mut Ui) {
        if self
            .refreshed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(1))
        {
            self.recent = output::recent(
                &self.settings,
                self.settings.num("RecentStripCount", 1, 300) as usize,
            );
            self.gallery.retain(|p| self.recent.contains(p));
            self.thumbs.retain(|p, _| self.recent.contains(p));
            self.refreshed = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut loaded = false;
                for p in self.recent.clone() {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(100., 68.), Sense::click_and_drag());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    if !loaded && !self.thumbs.contains_key(&p) {
                        if let Ok(img) = image::open(&p) {
                            let small = img.thumbnail(96, 64).into_rgba8();
                            self.thumbs.insert(p.clone(), texture(ui.ctx(), &small));
                        }
                        loaded = true;
                        ui.ctx().request_repaint();
                    }
                    if self.gallery.contains(&p) || p == self.path {
                        ui.painter().rect_filled(rect, 4., Color32::LIGHT_BLUE);
                    }
                    if let Some(t) = self.thumbs.get(&p) {
                        ui.painter().image(
                            t.id(),
                            Rect::from_center_size(rect.center(), t.size_vec2()),
                            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                    let resp = resp.on_hover_text(format!("{}\nCtrl or Shift to select several, middle-click for a new window, drag to attach, Delete for Recycle Bin", p.display()));
                    if resp.clicked() {
                        if ui.input(|i| i.modifiers.shift) {
                            let a = self
                                .recent
                                .iter()
                                .position(|x| x == self.anchor.as_ref().unwrap_or(&self.path))
                                .unwrap_or(0);
                            let b = self.recent.iter().position(|x| x == &p).unwrap();
                            self.gallery = self.recent[a.min(b)..=a.max(b)].to_vec();
                        } else if ui.input(|i| i.modifiers.ctrl) {
                            if self.gallery.contains(&p) {
                                self.gallery.retain(|x| x != &p)
                            } else {
                                self.gallery.push(p.clone())
                            }
                            self.anchor = Some(p.clone());
                        } else {
                            let r=self.open(p.clone(),true);
                            if r.is_ok() && self.path==p {self.gallery=vec![p.clone()]; self.anchor=Some(p.clone());}
                            self.result(r)
                        }
                    }
                    if resp.middle_clicked() {
                        self.result(child(&p))
                    }
                    if (resp.secondary_clicked() || resp.drag_started())
                        && !self.gallery.contains(&p)
                    {
                        self.gallery = vec![p.clone()];
                        self.anchor = Some(p.clone())
                    }
                    if resp.drag_started() {
                        let ordered:Vec<_>=self.recent.iter().filter(|file|self.gallery.contains(file)).cloned().collect();
                        self.result(drag(&ordered))
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Open").clicked() {
                            let r = self.open(p.clone(), true);
                            self.result(r);
                            ui.close_menu()
                        }
                        if ui.button("Open in new window").clicked() {
                            self.result(child(&p));
                            ui.close_menu()
                        }
                        if ui.button("Copy image").clicked() {
                            self.result(Frame::open(&p).and_then(|f| f.copy(null_mut())));
                            ui.close_menu()
                        }
                        if ui.button("Show in folder").clicked() {
                            let _ = Command::new("explorer.exe")
                                .arg(format!("/select,{}", p.display()))
                                .spawn();
                            ui.close_menu()
                        }
                        if ui
                            .button(format!("Move {} to Recycle Bin", self.gallery.len()))
                            .clicked()
                        {
                            let r = self.remove_recent();
                            self.result(r);
                            ui.close_menu()
                        }
                    });
                }
            })
        });
    }

    fn canvas(&mut self, ui: &mut Ui) {
        let f = &self.h.doc.base;
        let size = vec2(f.w as f32, f.h as f32);
        let fit = (ui.available_size() / size).min_elem().min(1.);
        self.fitted_zoom = fit;
        let zoom = if self.zoom > 0. { self.zoom } else { fit };
        let factor = ui.input(|i| i.zoom_delta());
        if factor != 1. {
            self.zoom = (zoom * factor).clamp(0.01, 16.)
        }
        if self.texture.is_none() {
            let mut doc = self.h.doc.clone();
            let limit = ui.ctx().input(|i| i.max_texture_side).min(8192) as f32;
            if size.max_elem() > limit {
                let d = size * (limit / size.max_elem());
                let _ = doc.resize(d.x.max(1.) as u32, d.y.max(1.) as u32);
            }
            let mut image = doc.flatten();
            for px in image.data.as_chunks_mut::<4>().0 {
                px.swap(0, 2)
            }
            self.texture = Some(ui.ctx().load_texture(
                "capture",
                ColorImage::from_rgba_unmultiplied([image.w as _, image.h as _], &image.data),
                TextureOptions::LINEAR,
            ))
        }
        ScrollArea::both().drag_to_scroll(false).show(ui, |ui| {
            let (r, resp) = ui.allocate_exact_size(size * zoom, Sense::click_and_drag());
            if resp.clicked() || resp.drag_started() {
                self.gallery.clear()
            }
            let from = |p: Pos2| ((p - r.min) / zoom).clamp(Vec2::ZERO, size).to_pos2();
            let to = |p: Pos2| r.min + p.to_vec2() * zoom;
            let paint = ui.painter_at(r);
            paint.image(
                self.texture.as_ref().unwrap().id(),
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            let shift = ui.input(|i| i.modifiers.shift);
            let tolerance = 7. / zoom;
            let handles = |m: &Mark| {
                let mut v = vec![m.a, m.b];
                if !m.line() {
                    v.extend([pos2(m.a.x, m.b.y), pos2(m.b.x, m.a.y)])
                }
                if m.tool == "Callout" {
                    v.push(m.tail)
                }
                v
            };
            let selected = self
                .crop
                .as_ref()
                .or_else(|| self.selected.map(|i| &self.h.doc.marks[i]));
            if let Some(m) = selected {
                if !m.line() {
                    paint.rect_stroke(
                        Rect::from_two_pos(to(m.a), to(m.b)),
                        0.,
                        Stroke::new(1.5f32, Color32::LIGHT_BLUE),
                        StrokeKind::Inside,
                    );
                }
                for p in handles(m) {
                    paint.circle_filled(to(p), 4., Color32::LIGHT_BLUE);
                }
            }
            let hit = |p: Pos2, doc: &Document| doc.marks.iter().rposition(|m| m.hit(p, tolerance));
            if resp.drag_started() {
                let p = from(ui.input(|i| i.pointer.press_origin()).unwrap_or(r.min));
                let handle = selected
                    .and_then(|m| handles(m).iter().position(|q| p.distance(*q) < tolerance));
                let moving = selected.is_some_and(|m| m.hit(p, tolerance));
                let mut mode = handle.unwrap_or(5);
                self.typing = false;
                if self.tool == "Crop" {
                    if !moving && handle.is_none() {
                        self.crop = Some(Mark::new(&self.settings, "Crop", p));
                        mode = 1
                    }
                } else {
                    self.h.checkpoint();
                    if !moving && handle.is_none() {
                        if self.tool == "Select" {
                            self.selected = hit(p, &self.h.doc)
                        } else {
                            self.selected = Some(self.h.doc.marks.len());
                            self.h
                                .doc
                                .marks
                                .push(Mark::new(&self.settings, &self.tool, p));
                            mode = 1
                        }
                    }
                }
                self.drawing = Some((mode, p))
            }
            if resp.dragged() || resp.drag_stopped() {
                if let (Some((mode, last)), Some(p)) = (self.drawing, resp.interact_pointer_pos()) {
                    let p = from(p);
                    if let Some(m) = self
                        .crop
                        .as_mut()
                        .or_else(|| self.selected.map(|i| &mut self.h.doc.marks[i]))
                    {
                        match mode {
                            0 => m.a = p,
                            1 => m.set_end(p, shift),
                            2 => {
                                m.a.x = p.x;
                                m.b.y = p.y
                            }
                            3 => {
                                m.a.y = p.y;
                                m.b.x = p.x
                            }
                            4 => m.tail = p,
                            _ => m.translate(p - last),
                        }
                        if self.crop.is_none() {
                            self.change()
                        }
                    }
                    self.drawing = Some((mode, p));
                }
            }
            if resp.drag_stopped() {
                self.drawing = None;
                if let Some(i) = self.selected {
                    let m = &self.h.doc.marks[i];
                    if matches!(m.tool.as_str(), "Callout" | "Text") && m.text.is_empty() {
                        self.typing = true;
                        self.focus = true
                    }
                }
            }
            if resp.double_clicked() && self.crop.is_some() {
                let r = self.apply_crop();
                self.result(r)
            } else if resp.clicked() && self.crop.is_none() {
                let p = from(resp.interact_pointer_pos().unwrap());
                self.typing = false;
                self.selected = hit(p, &self.h.doc);
                if self.selected.is_none() && matches!(self.tool.as_str(), "Text" | "Callout") {
                    let mut m = Mark::new(&self.settings, &self.tool, p);
                    m.b = p + vec2(210., 74.);
                    self.h.checkpoint();
                    self.selected = Some(self.h.doc.marks.len());
                    self.h.doc.marks.push(m);
                    self.change();
                    self.typing = true;
                    self.focus = true;
                } else if resp.double_clicked()
                    && self.selected.is_some_and(|i| {
                        matches!(self.h.doc.marks[i].tool.as_str(), "Text" | "Callout")
                    })
                {
                    self.h.checkpoint();
                    self.typing = true;
                    self.focus = true;
                }
            }
            if self.texture.is_none() {
                ui.ctx().request_repaint()
            }
        });
    }
}
fn texture(ctx: &egui::Context, img: &image::RgbaImage) -> TextureHandle {
    ctx.load_texture(
        "thumbnail",
        ColorImage::from_rgba_unmultiplied([img.width() as _, img.height() as _], img),
        TextureOptions::LINEAR,
    )
}
impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.can_leave() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose)
        }
        let r = self.shortcuts(ctx);
        self.result(r);
        TopBottomPanel::top("tools").show(ctx, |ui| {
            ui.add_space(4.);
            self.toolbar(ui);
            ui.add_space(4.);
        });
        TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .toggle_value(&mut self.strip, "Recent captures")
                    .changed()
                {
                    self.gallery.clear();
                    let r = load().and_then(|mut s| {
                        s["ShowRecentStrip"] = self.strip.into();
                        save(&s)
                    });
                    self.result(r)
                }
                ui.label(format!(
                    "{} × {}   {}{}",
                    self.h.doc.base.w,
                    self.h.doc.base.h,
                    self.path
                        .file_name()
                        .unwrap_or(std::ffi::OsStr::new("Unsaved capture"))
                        .to_string_lossy(),
                    if self.dirty { " *" } else { "" }
                ));
                if self.gallery.len() > 1 {
                    ui.label(format!("{} selected", self.gallery.len()));
                }
                ui.label(&self.status);
            });
            if self.strip {
                self.timeline(ui)
            }
        });
        CentralPanel::default().show(ctx, |ui| self.canvas(ui));
        if let Some([mut w, mut h]) = self.resize {
            let orig = &self.h.doc.base;
            let (ow, oh) = (orig.w as f32, orig.h as f32);
            egui::Window::new("Resize")
                .collapsible(false)
                .show(ctx, |ui| {
                    let mut percent = w as f32 * 100. / ow;
                    ui.horizontal(|ui| {
                        if ui
                            .add(DragValue::new(&mut w).range(1..=60000).suffix(" px"))
                            .changed()
                        {
                            h = (w as f32 * oh / ow).round() as _
                        }
                        if ui
                            .add(DragValue::new(&mut h).range(1..=60000).suffix(" px"))
                            .changed()
                        {
                            w = (h as f32 * ow / oh).round() as _
                        }
                        if ui
                            .add(DragValue::new(&mut percent).range(0.1..=2000.).suffix("%"))
                            .changed()
                        {
                            w = (ow * percent / 100.).round() as _;
                            h = (oh * percent / 100.).round() as _
                        }
                    });
                    self.resize = Some([w, h]);
                    if ui.button("Apply").clicked() {
                        self.h.checkpoint();
                        let r = self.h.doc.resize(w, h);
                        self.result(r);
                        self.change();
                        self.zoom = 0.;
                        self.resize = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.resize = None
                    }
                });
        }
    }
}
