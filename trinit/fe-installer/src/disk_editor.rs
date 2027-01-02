//! Edytor na istniejącej stronie partycjonowania. Odczyt urządzeń działa
//! poza wątkiem GTK. Zmiana dysku lub trybu unieważnia stary wynik i plan.
use super::{AppState, Lang};
use crate::disk_plan::{Selection, Table, Target, MIN_MIB};
use gtk4::{glib, prelude::*, CheckButton, Label, Orientation};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

fn msg(lang: Lang, key: &str) -> &'static str {
    let translations=match key {
        "free"=>["Nieprzydzielone","Unallocated","Nicht zugeordnet","Sin asignar","Не размечено","Ayrılmamış"],
        "keep"=>["Zachowaj","Keep","Behalten","Conservar","Сохранить","Koru"],
        "format"=>["Formatuj","Format","Formatieren","Formatear","Форматировать","Biçimlendir"],
        "new"=>["Utwórz","Create","Erstellen","Crear","Создать","Oluştur"],
        "refresh"=>["Odśwież","Refresh","Aktualisieren","Actualizar","Обновить","Yenile"],
        "scan"=>["Odczyt partycji…","Reading partitions…","Partitionen lesen…","Leyendo particiones…","Чтение разделов…","Bölümler okunuyor…"],
        "error"=>["Nie można użyć dysku. Sprawdź GPT, montowania i dostęp do urządzeń.","Cannot use this disk. Check GPT, mounts and device access.","GPT, Einbindungen und Zugriff prüfen.","Comprueba GPT, montajes y acceso al disco.","Проверьте GPT, точки монтирования и доступ.","GPT, bağlama ve erişimi denetleyin."],
        "device"=>["Partycja","Partition","Partition","Partición","Раздел","Bölüm"],
        "size"=>["Rozmiar","Size","Größe","Tamaño","Размер","Boyut"],
        "use"=>["Przeznaczenie","Use","Verwendung","Uso","Назначение","Kullanım"],
        "dual"=>["Wybierz wolny obszar. Fern zachowa istniejące partycje i doda drugi system do GRUB-a.","Choose unallocated space. Fern keeps existing partitions and adds the other OS to GRUB.","Freien Bereich wählen. Partitionen bleiben erhalten, GRUB zeigt beide Systeme.","Elige espacio sin asignar. GRUB mostrará ambos sistemas.","Выберите свободное место. GRUB покажет обе системы.","Boş alanı seçin. GRUB her iki sistemi gösterecek."],
        "manual"=>["Wybierz miejsce na / (Btrfs). Zapis nastąpi po potwierdzeniu instalacji.","Choose space for / (Btrfs). Changes apply only after confirmation.","Platz für / (Btrfs) wählen. Erst nach Bestätigung wird geschrieben.","Elige espacio para / (Btrfs). Los cambios requieren confirmación.","Выберите место для / (Btrfs). Изменения после подтверждения.","/ (Btrfs) için yer seçin. Değişiklikler onaydan sonra uygulanır."],
        "space"=>["Potrzeba co najmniej 8 GiB w jednym obszarze. Zmniejsz partycję w obecnym systemie przed instalacją.","At least 8 GiB in one region is required. Shrink a partition in the current OS first.","Mindestens 8 GiB am Stück erforderlich. Im alten System Platz schaffen.","Se necesitan 8 GiB contiguos. Libera espacio en el sistema actual.","Нужны 8 ГиБ подряд. Освободите место в текущей системе.","En az 8 GiB bitişik alan gerekli. Mevcut sistemde yer açın."],
        "esp"=>["Potrzebna jest partycja EFI (FAT) z programem rozruchowym drugiego systemu.","An EFI partition (FAT) with another OS boot loader is required.","EFI-Partition (FAT) mit anderem Bootloader erforderlich.","Se requiere una partición EFI (FAT) con otro gestor de arranque.","Нужен раздел EFI (FAT) с загрузчиком другой ОС.","Diğer sistemin önyükleyicisini içeren EFI (FAT) bölümü gerekli."],
        "wipe"=>["Wszystkie dane na tej partycji zostaną usunięte.","All data on this partition will be lost.","Alle Daten dieser Partition werden gelöscht.","Se borrarán todos los datos de esta partición.","Все данные этого раздела будут удалены.","Bu bölümdeki tüm veriler silinecek."],
        _=>unreachable!(),
    };
    translations[lang as usize]
}

pub fn describe(s: &Selection, lang: Lang) -> String {
    let esp = match s.esp {
        Some(n) => format!("{} {}", msg(lang, "keep"), s.table.path(n).display()),
        None => format!("{} EFI 512 MiB", msg(lang, "new")),
    };
    let root = match s.target {
        Target::Existing(n) => format!(
            "{} {} → / · {}",
            msg(lang, "format"),
            s.table.path(n).display(),
            msg(lang, "wipe")
        ),
        Target::Free(at) => format!(
            "{} / · {} · +{} MiB",
            msg(lang, "new"),
            s.table.disk.display(),
            at / s.table.per_mib
        ),
    };
    format!(
        "{root} · Btrfs · {} MiB\n{esp} → /boot/efi · FAT · GRUB",
        s.mib
    )
}

fn line(text: &str) -> Label {
    Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .max_width_chars(72)
        .build()
}

impl AppState {
    pub(super) fn reload_editor(self: &Rc<Self>) {
        let generation = self.disk_scan.get() + 1;
        self.disk_scan.set(generation);
        self.selection.replace(None);
        self.refresh_next_sensitivity();
        while let Some(w) = self.editor.first_child() {
            self.editor.remove(&w)
        }
        let erase = self.partition_mode.borrow().as_str() == "erase";
        if let Some((grub, triboot)) = self.boot_options.borrow().as_ref() {
            if !erase {
                grub.set_active(true)
            }
            triboot.set_sensitive(erase && !cfg!(target_arch = "aarch64"));
        }
        self.editor.set_visible(!erase);
        if erase {
            return;
        }
        let Some(disk) = self.selected_disk.borrow().clone() else {
            return;
        };
        let lang = self.lang.get();
        let top = gtk4::Box::new(Orientation::Horizontal, 12);
        let info = line(msg(lang, "scan"));
        info.set_hexpand(true);
        top.append(&info);
        let refresh = gtk4::Button::with_label(msg(lang, "refresh"));
        let weak = Rc::downgrade(self);
        refresh.connect_clicked(move |_| {
            if let Some(st) = weak.upgrade() {
                st.reload_editor()
            }
        });
        top.append(&refresh);
        self.editor.append(&top);
        let weak = Rc::downgrade(self);
        let worker = std::thread::spawn(move || Table::scan(&PathBuf::from(disk)));
        let mut job = Some(worker);
        glib::timeout_add_local(Duration::from_millis(70), move || {
            let Some(st) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if st.disk_scan.get() != generation {
                return glib::ControlFlow::Break;
            }
            if job.as_ref().is_some_and(|j| !j.is_finished()) {
                return glib::ControlFlow::Continue;
            }
            match job.take().unwrap().join() {
                Ok(Ok(table)) => {
                    let dual = st.partition_mode.borrow().as_str() == "dual";
                    info.set_text(msg(lang, if dual { "dual" } else { "manual" }));
                    st.show_table(Rc::new(table), dual);
                }
                result => {
                    eprintln!("Odczyt GPT: {result:?}");
                    info.set_text(msg(lang, "error"));
                }
            }
            glib::ControlFlow::Break
        });
    }

    fn show_table(self: &Rc<Self>, table: Rc<Table>, dual: bool) {
        let lang = self.lang.get();
        let efi = table.parts.iter().find(|p| p.esp()).map(|p| p.number);
        let esp = Rc::new(Cell::new(efi));
        let target = Rc::new(Cell::new(None::<Target>));
        let size = gtk4::SpinButton::with_range(MIN_MIB as f64, MIN_MIB as f64, 256.);
        size.set_numeric(true);
        size.set_width_chars(9);
        size.set_sensitive(false);
        let preview = line("");
        let map = gtk4::DrawingArea::builder()
            .content_height(32)
            .hexpand(true)
            .build();
        map.add_css_class("disk-map");
        {
            let table = table.clone();
            let target = target.clone();
            let esp = esp.clone();
            let spin = size.downgrade();
            map.set_draw_func(move |_, cr, w, h| {
                let end = table
                    .parts
                    .iter()
                    .map(|p| p.start + p.size)
                    .chain(table.free().iter().map(|(a, b)| a + b * table.per_mib))
                    .max()
                    .unwrap_or(1);
                let scale = w as f64 / end as f64;
                let paint = |start: u64, len: u64, (r, g, b): (f64, f64, f64)| {
                    cr.set_source_rgb(r, g, b);
                    cr.rectangle(
                        start as f64 * scale,
                        0.,
                        (len as f64 * scale - 1.).max(2.),
                        h as f64,
                    );
                    let _ = cr.fill();
                };
                for p in &table.parts {
                    let color = if esp.get() == Some(p.number) {
                        (0.11, 0.54, 0.54)
                    } else if target.get() == Some(Target::Existing(p.number)) {
                        (0.80, 0.29, 0.11)
                    } else {
                        (0.35, 0.43, 0.55)
                    };
                    paint(p.start, p.size, color);
                }
                if let (Some(Target::Free(mut at)), Some(spin)) = (target.get(), spin.upgrade()) {
                    if esp.get().is_none() {
                        paint(at, 512 * table.per_mib, (0.11, 0.54, 0.54));
                        at += 512 * table.per_mib;
                    }
                    paint(at, spin.value() as u64 * table.per_mib, (0.14, 0.37, 0.8));
                }
            });
        }
        self.editor.append(&map);
        let grid = gtk4::Grid::builder()
            .row_spacing(6)
            .column_spacing(14)
            .build();
        grid.add_css_class("disk-grid");
        for (i, key) in ["device", "size", "use"].iter().enumerate() {
            let l = line(msg(lang, key));
            l.add_css_class("disk-heading");
            l.set_hexpand(true);
            grid.attach(&l, i as i32, 0, 1, 1);
        }
        let update = {
            let table = table.clone();
            let target = target.clone();
            let esp = esp.clone();
            let preview = preview.clone();
            let weak = Rc::downgrade(self);
            let map = map.clone();
            Rc::new(move |spin: &gtk4::SpinButton| {
                let Some(st) = weak.upgrade() else { return };
                map.queue_draw();
                let Some(target) = target.get() else {
                    preview.set_text("");
                    preview.remove_css_class("note");
                    st.selection.replace(None);
                    st.refresh_next_sensitivity();
                    return;
                };
                let choice = Selection {
                    table: (*table).clone(),
                    esp: esp.get(),
                    target,
                    mib: spin.value() as u64,
                    dual,
                };
                if choice.validate().is_ok() {
                    preview.set_text(&describe(&choice, lang));
                    if matches!(target, Target::Existing(_)) {
                        preview.add_css_class("note")
                    } else {
                        preview.remove_css_class("note")
                    }
                    st.selection.replace(Some(choice));
                } else {
                    st.selection.replace(None);
                    preview.set_text(msg(lang, "space"));
                }
                st.refresh_next_sensitivity();
            })
        };
        let on_size = update.clone();
        size.connect_value_changed(move |spin| on_size(spin));
        let mut rows: Vec<_> = table
            .parts
            .iter()
            .map(|p| (p.start, p.size / table.per_mib, Some(p)))
            .collect();
        rows.extend(table.free().into_iter().map(|(at, len)| (at, len, None)));
        rows.sort_by_key(|r| r.0);
        let mut egroup = None::<CheckButton>;
        let mut group = None::<CheckButton>;
        let mut largest = None::<(u64, CheckButton)>;
        for (i, (at, len, part)) in rows.into_iter().enumerate() {
            let row = i as i32 + 1;
            let name = part
                .map(|p| format!("{}  {}", table.path(p.number).display(), p.fs))
                .unwrap_or_else(|| format!("{}  +{} MiB", msg(lang, "free"), at / table.per_mib));
            let label = line(&name);
            label.set_hexpand(true);
            grid.attach(&label, 0, row, 1, 1);
            grid.attach(&line(&format!("{len} MiB")), 1, row, 1, 1);
            let candidate = part.map_or(Target::Free(at), |p| Target::Existing(p.number));
            if let Some(p) = part.filter(|p| p.esp()) {
                let n = p.number;
                if table.parts.iter().filter(|p| p.esp()).count() == 1 {
                    grid.attach(&line("/boot/efi"), 2, row, 1, 1);
                    continue;
                }
                let b = CheckButton::with_label("/boot/efi");
                b.set_group(egroup.as_ref());
                egroup.get_or_insert_with(|| b.clone());
                b.set_active(Some(n) == efi);
                let esp = esp.clone();
                let spin = size.clone();
                let update = update.clone();
                b.connect_toggled(move |b| {
                    if b.is_active() {
                        esp.set(Some(n));
                        update(&spin)
                    }
                });
                grid.attach(&b, 2, row, 1, 1);
            } else if let Some(max) = table.capacity(candidate, efi, dual) {
                let b = CheckButton::with_label(&format!(
                    "{} /",
                    msg(lang, if part.is_none() { "new" } else { "format" })
                ));
                b.set_group(group.as_ref());
                group.get_or_insert_with(|| b.clone());
                let target = target.clone();
                let spin = size.clone();
                let update = update.clone();
                b.connect_toggled(move |b| {
                    if b.is_active() {
                        target.set(Some(candidate));
                        spin.set_range(MIN_MIB as f64, max as f64);
                        spin.set_value(max as f64);
                        spin.set_sensitive(matches!(candidate, Target::Free(_)));
                    } else {
                        target.set(None);
                        spin.set_sensitive(false);
                    }
                    update(&spin);
                });
                grid.attach(&b, 2, row, 1, 1);
                if part.is_none() && largest.as_ref().is_none_or(|(n, _)| *n < max) {
                    largest = Some((max, b));
                }
            } else if part.is_some() {
                grid.attach(&line(msg(lang, "keep")), 2, row, 1, 1);
            }
        }
        self.editor.append(&grid);
        if group.is_some() {
            let controls = gtk4::Box::new(Orientation::Horizontal, 10);
            controls.append(&Label::new(Some(&format!(
                "{} /  (MiB)",
                msg(lang, "size")
            ))));
            controls.append(&size);
            self.editor.append(&controls);
            if let Some((_, b)) = largest {
                b.set_active(true)
            }
        } else {
            preview.add_css_class("note");
            preview.set_text(msg(
                lang,
                if dual && efi.is_none() {
                    "esp"
                } else {
                    "space"
                },
            ));
        }
        self.editor.append(&preview);
    }
}
