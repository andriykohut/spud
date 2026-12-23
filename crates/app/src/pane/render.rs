//! Drawing a pane: the path bar, the file table, the bars, notes and the status
//! line.

use super::*;

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        // The pane keeps its focused look while its own prompt, bar or path field has the keys.
        let active = self.focus_handle(cx).contains_focused(window, cx)
            || self.prompt_focus.is_focused(window)
            || (self.bar.iter().map(|(_, input)| input))
                .chain(self.go_to.iter().map(|go_to| &go_to.input))
                .chain(self.find_line.iter().map(|line| &line.input))
                .any(|input| input.focus_handle(cx).contains_focused(window, cx));
        let table = self.table.read(cx);
        let files = table.delegate();
        let count = files.entries.len();
        let (summary, marked) = match (files.range(table.selected_row()), files.marks.count()) {
            (Some(range), _) => {
                let n = range.clone().count();
                let summary = match total_size(range.map(|ix| &files.entries[ix])) {
                    Some(size) => t!("pane-in-range", count = n, size = size),
                    None => t!("pane-in-range-no-size", count = n),
                };
                (summary, true)
            }
            (None, 0) => {
                let summary = match total_size(files.entries.iter().filter(|e| !e.is_dir)) {
                    Some(size) => t!("pane-listed", count = count, size = size),
                    None => t!("pane-items", count = count),
                };
                (summary, false)
            }
            (None, marked) => {
                let summary = match total_size(files.marks.marked().map(|ix| &files.entries[ix])) {
                    Some(size) => t!("pane-marked", count = marked, size = size),
                    None => t!("pane-marked-no-size", count = marked),
                };
                (summary, true)
            }
        };
        let position = match table.selected_row() {
            Some(row) if count > 0 => format!("{} / {count}", row + 1),
            _ => count.to_string(),
        };
        let cursor = table.selected_row();
        // Files dragged over the pane, while a drag is on: a drag that ended elsewhere may not
        // have said so here. Nothing can be dropped inside an archive.
        let drop_to = self
            .dropping
            .as_ref()
            .filter(|_| cx.has_active_drag() && self.archive.is_none())
            .map(|dropping| self.drop_target(dropping, cx));
        let drop_row = drop_to.as_ref().and_then(|to| to.row);
        let found = self.find_text(cx);
        let hint = drop_to.as_ref().map(|to| {
            let name = folder_name(&to.folder);
            if to.going.is_empty() {
                t!("pane-drop-already-in", name = name)
            } else if to.extract {
                t!("pane-drop-extract", what = what(&to.going), name = name)
            } else {
                t!("pane-drop-copy", what = what(&to.going), name = name)
            }
        });
        let in_archive = self.archive.is_some();
        let settings = Store::get(cx);
        let (icons, colours) = (settings.switch(&ICONS), settings.switch(&COLOUR_BY_KIND));
        let scaled = |pixels: f32| ink::scaled_px(pixels, window);
        let scale = window.rem_size() / px(ink::BASE);
        // Half the window's content, less the margin and half the gap the workspace leaves,
        // and the frame's line on each side.
        let width = content_width(window) / 2. - margin(window) * 1.5 - px(2.);
        let (size_width, modified_width) = column_widths(window, cx);
        let name_min = scaled(NAME_MIN);
        let taken = [px(0.), size_width, size_width + modified_width];
        let columns = (1..=3)
            .rev()
            .find(|&n| width - taken[n - 1] >= name_min)
            .unwrap_or(1);
        // Name, the column always shown, takes what's left, however little.
        let name_width = (width - taken[columns - 1]).max(px(0.));
        let gutter = keys::vim(cx).then(|| {
            let count = self.table.read(cx).delegate().entries.len();
            gutter_width(count, window, cx)
        });
        let layout = (
            name_width,
            size_width,
            modified_width,
            columns,
            scale,
            gutter,
        );
        self.table.update(cx, |table, cx| {
            let files = table.delegate_mut();
            files.cursor = cursor;
            files.active = active;
            files.in_archive = in_archive;
            files.icons = icons;
            files.colours = colours;
            files.drop_row = drop_row;
            files.found = found;
            let shown = (
                files.name_width,
                files.size_width,
                files.modified_width,
                files.columns,
                files.scale,
                files.gutter,
            );
            if shown != layout {
                (
                    files.name_width,
                    files.size_width,
                    files.modified_width,
                    files.columns,
                    files.scale,
                    files.gutter,
                ) = layout;
                table.refresh(cx);
            }
        });
        let tab_row = self
            .tab_row
            .then(|| self.tab_row(active, width, window, cx));
        let theme = cx.theme();
        let accent = theme.blue;
        let mut parts = path_parts(&self.dir);
        // A path too long for the bar loses its outer folders, so the folder shown stays in view.
        let room = width - scaled(28.);
        // The bar's text takes the font the window's text style gives it, as measured here.
        let inherited = window.text_style().font();
        let text_width = |text: &str, weight: FontWeight| {
            let font = Font {
                weight,
                ..inherited.clone()
            };
            text_width(window, text, font, scaled(PATH_TEXT))
        };
        // Each part but the last is followed by a separator and its margins.
        let separator = text_width(MAIN_SEPARATOR_STR, FontWeight::NORMAL) + scaled(12.);
        let fits = |parts: &[(String, PathBuf)]| {
            let Some(((shown, _), outer)) = parts.split_last() else {
                return true;
            };
            let outer = outer.iter().fold(px(0.), |sum, (part, _)| {
                sum + text_width(part, FontWeight::NORMAL) + separator
            });
            outer + text_width(shown, FontWeight::MEDIUM) <= room
        };
        if !fits(&parts) {
            let up = parts[0].1.parent().map(Path::to_path_buf);
            parts.insert(0, ("…".into(), up.unwrap_or_default()));
            while parts.len() > 2 && !fits(&parts) {
                parts[0].1 = parts.remove(1).1;
            }
        }
        let last = parts.len() - 1;
        // The status's summary and free space, which take only the room the rest of it leaves.
        // Inside an archive, which nothing can be put into, the summary names the archive instead
        // of telling the free space.
        let summary = match self.archive() {
            Some(archive) => t!(
                "pane-in-archive",
                count = summary,
                name = file_name(archive)
            ),
            None => summary,
        };
        let summary = div()
            .id("pane-summary")
            .min_w_0()
            .truncate()
            .aria_label(summary.clone())
            .when(marked, |summary| summary.text_color(theme.yellow))
            .child(summary)
            .test_support();
        let free = self.free.filter(|_| self.archive.is_none()).map(|free| {
            let free = t!("pane-free", size = format_size(free));
            div()
                .id("pane-free")
                .min_w_0()
                .truncate()
                .aria_label(free.clone())
                .child(free)
                .test_support()
        });
        let mono = theme.mono_font_family.clone();
        let here = if active {
            theme.foreground
        } else {
            rgb(tones.folder_inactive).into()
        };

        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::reveal))
            .on_action(cx.listener(Self::parent))
            .map(|list| Self::vim_actions(list, cx))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.travel(Way::Back, cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.travel(Way::Forward, cx)))
            .on_action(cx.listener(Self::bookmark_this_folder))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    this.focus_handle(cx).focus(window, cx);
                    this.travel(Way::Back, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| {
                    this.focus_handle(cx).focus(window, cx);
                    this.travel(Way::Forward, cx);
                }),
            )
            .on_action(cx.listener(Self::toggle_mark))
            .on_action(cx.listener(Self::mark_up))
            .on_action(cx.listener(Self::mark_down))
            .on_action(cx.listener(Self::mark_to_start))
            .on_action(cx.listener(Self::mark_to_end))
            .on_action(cx.listener(Self::mark_all))
            .on_action(cx.listener(Self::invert_marks))
            .on_action(cx.listener(Self::clear_marks))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_permanently))
            .on_action(cx.listener(Self::confirm_prompt))
            .on_action(cx.listener(Self::cancel_prompt))
            .on_action(cx.listener(Self::rename))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::extract_here))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &GoToPath, window, cx| this.open_go_to(window, cx)))
            .on_action(cx.listener(Self::fill_in))
            .on_action(cx.listener(Self::confirm_field))
            .on_action(cx.listener(Self::cancel_field))
            .on_action(cx.listener(|this, _: &NextClash, _, cx| this.cycle_clash(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousClash, _, cx| this.cycle_clash(true, cx)))
            .on_action(
                cx.listener(|this, _: &NextFormat, window, cx| {
                    this.cycle_format(false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &PreviousFormat, window, cx| {
                this.cycle_format(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SortByName, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Name), cx)
            }))
            .on_action(cx.listener(|this, _: &SortBySize, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Size), cx)
            }))
            .on_action(cx.listener(|this, _: &SortByModified, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Modified), cx)
            }))
            .on_action(cx.listener(|this, _: &ReverseSort, _, cx| {
                this.set_sort(this.sort(cx).reversed(), cx)
            }))
            // Both panes follow the setting, through the store.
            .on_action(cx.listener(|_, _: &ToggleHidden, _, cx| {
                let shown = Store::get(cx).switch(&SHOW_HIDDEN);
                Store::set(&SHOW_HIDDEN, Value::Switch(!shown), cx);
            }))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| {
                this.with_tabs(cx, |this, cx| {
                    let (select, _, _) = this.held(cx);
                    this.open_tab(this.dir.clone(), select, cx);
                })
            }))
            .on_action(cx.listener(|this, _: &OpenInNewTab, _, cx| {
                this.with_tabs(cx, |this, cx| {
                    if let Some(row) = this.table.read(cx).selected_row() {
                        this.open_in_new_tab_at(row, cx);
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                this.with_tabs(cx, |this, cx| this.close_tab(this.shown, cx))
            }))
            // With a count typed before it, as in vim's 3gt, goes to that tab.
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                this.with_tabs(cx, |this, cx| match this.take_count() {
                    Some(n) => this.go_to_tab(n - 1, cx),
                    None => this.step_tab(1, cx),
                })
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| {
                this.with_tabs(cx, |this, cx| match this.take_count() {
                    Some(n) => this.go_to_tab(n - 1, cx),
                    None => this.step_tab(this.tabs.len() - 1, cx),
                })
            }))
            .on_action(cx.listener(|this, _: &GoToTab1, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(0, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab2, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(1, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab3, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(2, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab4, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(3, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab5, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(4, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab6, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(5, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab7, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(6, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab8, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(7, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToLastTab, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(this.tabs.len() - 1, cx))
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drag_move(
                cx.listener(|this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let inside = ev.bounds.contains(&ev.event.position);
                    let paths = inside.then(|| ev.drag(cx).paths().to_vec());
                    this.drag_over(paths, false, cx);
                }),
            )
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedRows>, _, cx| {
                let inside = ev.bounds.contains(&ev.event.position);
                let rows = ev.drag(cx);
                let paths = inside.then(|| rows.paths(cx));
                this.drag_over(paths, rows.in_archive, cx);
            }))
            .map(|root| {
                #[cfg(target_os = "linux")]
                let root = root.on_drag_move(cx.listener(Self::drag_out_of_window));
                root
            })
            .size_full()
            .map(|pane| ink::framed(pane, active, cx))
            .children(tab_row)
            .child(
                // The path is the legend on the frame's top line, and a click anywhere on that
                // line opens the field a path is typed into, which takes its whole length.
                ink::legend(cx)
                    .id("pane-path")
                    .aria_label(self.dir.display().to_string())
                    .test_support()
                    .gap_0()
                    .overflow_hidden()
                    .text_size(ink::scaled(PATH_TEXT))
                    .text_color(rgb(tones.quiet))
                    .map(|bar| match &self.go_to {
                        Some(go_to) => {
                            let nowhere = go_to.missing && go_to.suggestions.is_empty();
                            let problem =
                                nowhere.then(|| Message::Problem(t!("pane-no-such-folder")));
                            bar.flex_1()
                                .text_color(theme.foreground)
                                .key_context(PATH_BAR)
                                // A one-line field does nothing with Up and Down, so they pick suggestions.
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    this.pick(-1, cx);
                                    cx.stop_propagation();
                                }))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    this.pick(1, cx);
                                    cx.stop_propagation();
                                }))
                                .child(name_field(&go_to.input, problem, cx))
                        }
                        None => {
                            bar.children(parts.into_iter().enumerate().map(|(ix, (part, path))| {
                                h_flex()
                                    .id(("path-part", ix))
                                    .test_support()
                                    .flex_none()
                                    .child(
                                        div()
                                            .when(ix == last, |part| {
                                                part.font_weight(FontWeight::MEDIUM)
                                                    .text_color(here)
                                            })
                                            .when(ix < last, |part| {
                                                part.hover(|part| part.text_color(here))
                                            })
                                            .child(part),
                                    )
                                    .when(ix < last, |part| {
                                        part.cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.go(path.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .mx(ink::scaled(6.))
                                                    .text_color(rgb(tones.separator))
                                                    .child(MAIN_SEPARATOR.to_string()),
                                            )
                                    })
                            }))
                        }
                    })
                    .map(|path| {
                        let line = ink::on_top_line().id("pane-path-line").child(path);
                        if self.go_to.is_some() {
                            line.top(ink::scaled((ink::LEGEND - GO_TO_FIELD) / 2.))
                                .h(ink::scaled(GO_TO_FIELD))
                        } else {
                            line.on_click(
                                cx.listener(|this, _, window, cx| this.open_go_to(window, cx)),
                            )
                        }
                    }),
            )
            .children(
                self.error
                    .clone()
                    .or_else(|| self.op_error.clone())
                    .map(|e| {
                        div()
                            .id("pane-error")
                            .aria_label(e.clone())
                            .test_support()
                            .px_3()
                            .text_color(theme.danger)
                            .child(e)
                    }),
            )
            .child(
                div()
                    .id("folder-menu")
                    .flex_1()
                    .min_h_0()
                    .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        if ev.button == MouseButton::Right {
                            this.table.focus_handle(cx).focus(window, cx);
                        }
                    }))
                    // Runs before the folder menu's own Shift+F10, which opens only when this
                    // passes the key on.
                    .on_action(cx.listener(Self::show_row_menu))
                    // Holds the rows still under the Shift+F10 menu, as a right-click menu does.
                    .when(self.table.read(cx).delegate().key_menu.is_some(), |list| {
                        list.child(deferred(
                            div()
                                .absolute()
                                .inset_0()
                                .on_scroll(|_, _, cx| cx.stop_propagation()),
                        ))
                    })
                    // The table's menu is empty past the last row and in an empty folder, which
                    // hands the right-click out to this one.
                    .context_menu({
                        let table = self.table.downgrade();
                        move |menu, _, cx| match table.upgrade() {
                            Some(table) => folder_menu(table.read(cx).delegate(), menu),
                            None => menu,
                        }
                    })
                    .child(
                        DataTable::new(&self.table)
                            .with_size(gpui_kit::component::Size::Size(scaled(ROW_HEIGHT)))
                            .header_row_height(scaled(ROW_HEIGHT))
                            .bordered(false)
                            // The cursor row and the pane's tone already show where the focus is.
                            .focus_ring(false),
                    ),
            )
            .child(match &self.prompt {
                Some(prompt) => {
                    let (question, keys) = prompt_text(prompt);
                    let text = format!("{question}   {keys}");
                    div()
                        .child(
                            div()
                                .id("pane-prompt")
                                .aria_label(text.clone())
                                .track_focus(&self.prompt_focus)
                                .key_context(PROMPT)
                                .min_h(ink::scaled(26.))
                                .px(ink::scaled(14.))
                                .py(ink::scaled(4.))
                                .flex()
                                .items_center()
                                .text_size(ink::scaled(12.))
                                .bg(theme.danger.opacity(0.12))
                                .text_color(theme.danger)
                                // The keys go under a question that leaves no room beside it.
                                .flex_wrap()
                                .gap_x(ink::scaled(20.))
                                .child(div().max_w_full().child(question))
                                .child(keys)
                                .test_support(),
                        )
                        .into_any_element()
                }
                None => match &self.bar {
                    Some((bar, input)) => {
                        // The setting after the field: its bar's key context, the id of the text
                        // naming it (also the slot's element id), and its value.
                        let (label, setting) = match bar {
                            Bar::NewFolder => (t!("cmd-new-folder").into_any_element(), None),
                            Bar::Transfer {
                                how,
                                sources,
                                on_clash,
                                ..
                            } => {
                                let label = transfer_label(*how, sources);
                                let label = div()
                                    .id("pane-transfer")
                                    .aria_label(label.clone())
                                    .child(label)
                                    .test_support();
                                (
                                    label.into_any_element(),
                                    Some((TRANSFER_BAR, "pane-on-clash", clash_name(*on_clash))),
                                )
                            }
                            Bar::Pack { sources } => {
                                let label = transfer_label(Transfer::Pack, sources);
                                let label = div()
                                    .id("pane-pack")
                                    .aria_label(label.clone())
                                    .child(label)
                                    .test_support();
                                let format = archive::pack_ending(&input.read(cx).value())
                                    .map_or("", |ending| &ending[1..]);
                                (
                                    label.into_any_element(),
                                    Some((PACK_BAR, "pane-format", format.to_string())),
                                )
                            }
                            Bar::Password { archive, wrong, .. } => {
                                let question = if *wrong {
                                    t!("archive-wrong-password")
                                } else {
                                    t!("archive-needs-password", name = file_name(archive))
                                };
                                let label = div()
                                    .id("pane-password")
                                    .aria_label(question.clone())
                                    .child(question)
                                    .test_support();
                                (label.into_any_element(), None)
                            }
                        };
                        h_flex()
                            .id("pane-bar")
                            .test_support()
                            .min_h(ink::scaled(26.))
                            .px(ink::scaled(14.))
                            .gap_2()
                            .text_size(ink::scaled(12.))
                            .text_color(rgb(tones.file))
                            .child(label)
                            .child(name_field(input, None, cx))
                            .when_some(setting, |bar, (context, id, value)| {
                                let name = t!(id);
                                // An empty value hides the slot, but Tab still steps it.
                                bar.key_context(context).when(!value.is_empty(), |bar| {
                                    bar.child(
                                        h_flex()
                                            .id(id)
                                            .aria_label(format!("{name} {value}"))
                                            .test_support()
                                            .flex_none()
                                            .gap_1()
                                            .text_color(theme.muted_foreground)
                                            .child(name)
                                            .child(div().text_color(theme.foreground).child(value))
                                            .child(ink::key_hint("Tab", cx).ml_2()),
                                    )
                                })
                            })
                            .into_any_element()
                    }
                    None => {
                        // The status is legends on the frame's bottom line, with the line
                        // showing between them: what the pane has to say and its summary on
                        // the left, the free space and the cursor's position on the right.
                        let legend = || ink::legend(cx);
                        let told = self.busy.is_some() || self.finding() || self.note.is_some();
                        ink::on_bottom_line()
                            .id("pane-status")
                            .test_support()
                            // What doesn't fit ends in "…"; the position on the right stays whole.
                            .font_family(mono)
                            .text_size(theme.mono_font_size)
                            .text_color(rgb(tones.quiet))
                            .map(|status| match &hint {
                                // While files are dragged over the pane, it says only where they'd go.
                                Some(hint) => status.child(
                                    legend().child(
                                        div()
                                            .id("pane-drop")
                                            .min_w_0()
                                            .truncate()
                                            .aria_label(hint.clone())
                                            .text_color(theme.foreground)
                                            .child(hint.clone())
                                            .test_support(),
                                    ),
                                ),
                                None => status
                                    .children(told.then(|| {
                                        legend()
                                            .overflow_hidden()
                                            .children(self.busy.as_ref().map(|busy| {
                                                div().min_w_0().truncate().child(busy.to_string())
                                            }))
                                            .children(self.finding().then(|| {
                                                let find =
                                                    t!("pane-find", text = self.find.as_str());
                                                div()
                                                    .id("pane-find")
                                                    .min_w_0()
                                                    .truncate()
                                                    .aria_label(find.clone())
                                                    .child(find)
                                                    .test_support()
                                            }))
                                            .children(self.note.clone().map(|note| {
                                                // No role, so no accessibility node of its
                                                // own: the region is the one a screen
                                                // reader meets, and it reads the note out.
                                                div()
                                                    .id("pane-note")
                                                    .min_w_0()
                                                    .truncate()
                                                    .aria_label(note.clone())
                                                    .text_color(theme.foreground)
                                                    .child(
                                                        LiveRegion::new(("said", self.notes), note)
                                                            .truncate(),
                                                    )
                                                    .test_support()
                                            }))
                                    }))
                                    // The summary and the free space take only the room the
                                    // rest leaves, so they go before what the pane says is cut.
                                    .child(
                                        h_flex()
                                            .h_full()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(legend().child(summary))
                                            .child(div().flex_1())
                                            .children(free.map(|free| legend().child(free))),
                                    )
                                    .child(
                                        legend().flex_none().child(
                                            div()
                                                .id("pane-position")
                                                .flex_none()
                                                .aria_label(position.clone())
                                                .child(position)
                                                .test_support(),
                                        ),
                                    ),
                            })
                            .into_any_element()
                    }
                },
            })
            // The bar leaves the frame's bottom line free, where the status is otherwise.
            // A question is drawn in place of the bar, so the bar's message waits with it.
            .children(
                self.bar_message(cx)
                    .filter(|_| self.prompt.is_none())
                    .map(|message| {
                        ink::on_bottom_line()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(cx.theme().mono_font_size)
                            .child(
                                ink::legend(cx).child(
                                    message_text(message, cx)
                                        .min_w_0()
                                        .truncate()
                                        .test_support(),
                                ),
                            )
                    }),
            )
            .children(self.suggestion_list(cx))
            .child(drop_catcher(cx.weak_entity()))
            .children(drop_to.filter(|to| to.row.is_none()).map(|_| {
                div()
                    .id("drop-outline")
                    .test_support()
                    .absolute()
                    .top(ink::scaled(ink::LEGEND / 2.))
                    .bottom(ink::scaled(ink::LEGEND / 2.))
                    .left_0()
                    .right_0()
                    .rounded(ink::scaled(7.))
                    .border_1()
                    .border_color(accent)
            }))
    }
}
