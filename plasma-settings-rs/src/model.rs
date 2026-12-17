// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Category / module tree, built like Plasma Settings' `ModulesModel`:
//! category definitions come from `categories/*.desktop`, KCMs attach themselves to
//! a category through `X-KDE-System-Settings-Parent-Category`.

use crate::desktopfile::{languages, DesktopEntry};
use crate::native::ABOUT_SYSTEM_PAGE;
use crate::plugins::{find_plugins, is_suitable, standalone_catalog, Plugin};
use std::collections::HashSet;

include!(concat!(env!("OUT_DIR"), "/categories.rs"));

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Category,
    /// A KCM, opened with `kcmshell6`.
    Module,
    /// A page implemented by this application (shell settings of the Rust DE).
    Native,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    /// Category id for categories, plugin id (or `native:...`) for the rest.
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub weight: i32,
    pub keywords: Vec<String>,
    pub children: Vec<usize>,
    pub is_root_category: bool,
}

pub struct Model {
    pub nodes: Vec<Node>,
    /// Node whose children are the top-level entries.
    pub top: usize,
    pub plugin_count: usize,
}

struct CategoryDef {
    id: String,
    parent: String,
    parent_v2: String,
    name: String,
    description: String,
    icon: String,
    weight: i32,
    is_root: bool,
    keywords: Vec<String>,
}

fn category_defs(langs: &[String]) -> Vec<CategoryDef> {
    CATEGORY_FILES
        .iter()
        .filter_map(|(file, text)| {
            let entry = DesktopEntry::parse(text);
            if entry.get("Enabled") == Some("false") {
                return None;
            }
            let id = entry.get("X-KDE-System-Settings-Category")?.to_owned();
            Some(CategoryDef {
                id,
                parent: entry.get("X-KDE-System-Settings-Parent-Category").unwrap_or("").to_owned(),
                parent_v2: entry.get("X-KDE-System-Settings-Parent-Category-V2").unwrap_or("").to_owned(),
                name: entry.localized("Name", langs).unwrap_or("").to_owned(),
                description: entry.localized("Comment", langs).unwrap_or("").to_owned(),
                icon: entry.get("Icon").unwrap_or("").to_owned(),
                weight: entry.get("X-KDE-Weight").and_then(|w| w.parse().ok()).unwrap_or(100),
                is_root: *file == "settings-root-category.desktop",
                keywords: entry
                    .localized("X-KDE-Keywords", langs)
                    .unwrap_or("")
                    .split(',')
                    .map(|k| k.trim().to_lowercase())
                    .filter(|k| !k.is_empty())
                    .collect(),
            })
        })
        .collect()
}

pub fn build(form_factor: &str, native: Vec<Node>) -> Model {
    build_with_plugins(form_factor, find_plugins(), native)
}

pub fn build_with_plugins(form_factor: &str, discovered: Vec<Plugin>, native: Vec<Node>) -> Model {
    let langs = languages();

    let native_ids: HashSet<String> = native.iter().map(|n| n.id.clone()).collect();
    let mut seen_ids: HashSet<String> = native_ids.clone();
    let mut plugins: Vec<Plugin> = Vec::new();

    for p in discovered {
        if is_suitable(&p, form_factor) && seen_ids.insert(p.id.clone()) {
            plugins.push(p);
        }
    }
    for p in standalone_catalog() {
        if is_suitable(&p, form_factor) && seen_ids.insert(p.id.clone()) {
            plugins.push(p);
        }
    }

    let cats = category_defs(&langs);

    let mut nodes = vec![Node {
        kind: Kind::Category,
        id: String::new(),
        name: String::new(),
        description: String::new(),
        icon: String::new(),
        weight: 0,
        keywords: Vec::new(),
        children: Vec::new(),
        is_root_category: false,
    }];
    fill(&mut nodes, 0, &cats, &plugins, 0);

    // Top-level categories have an empty parent, so they hang off the invisible root.
    // The special "root category" only carries loose modules (e.g. the landing page):
    // those are shown directly at the top level.
    let top = 0;
    prune(&mut nodes, top);
    let mut flattened = Vec::new();
    for c in std::mem::take(&mut nodes[top].children) {
        if nodes[c].is_root_category {
            flattened.extend(nodes[c].children.clone());
        } else {
            flattened.push(c);
        }
    }
    flattened.sort_by_key(|&c| nodes[c].weight);
    nodes[top].children = flattened;

    // Separate "About this System" so it is ALWAYS pinned directly at the top of the main list,
    // while shell-specific configuration pages stay grouped under "Plasma Mobile shell".
    let mut pinned_about: Option<Node> = None;
    let mut shell_nodes: Vec<Node> = Vec::new();
    for node in native {
        if node.id == ABOUT_SYSTEM_PAGE {
            pinned_about = Some(node);
        } else {
            shell_nodes.push(node);
        }
    }

    if !shell_nodes.is_empty() {
        let mut ids = Vec::new();
        for node in shell_nodes {
            nodes.push(node);
            ids.push(nodes.len() - 1);
        }
        let group = Node {
            kind: Kind::Category,
            id: "native".into(),
            name: "Plasma Mobile shell".into(),
            description: "Settings of this desktop environment".into(),
            icon: "preferences-desktop-plasma".into(),
            weight: 0,
            keywords: Vec::new(),
            children: ids,
            is_root_category: false,
        };
        nodes.push(group);
        let group_idx = nodes.len() - 1;
        nodes[top].children.insert(0, group_idx);
    }

    if let Some(about_node) = pinned_about {
        nodes.push(about_node);
        let about_idx = nodes.len() - 1;
        nodes[top].children.insert(0, about_idx);
    }

    Model { plugin_count: plugins.len(), nodes, top }
}

fn fill(nodes: &mut Vec<Node>, parent: usize, cats: &[CategoryDef], plugins: &[Plugin], depth: u32) {
    if depth > 8 {
        return;
    }
    let parent_id = nodes[parent].id.clone();
    for cat in cats {
        let matches = cat.parent == parent_id || (!cat.parent_v2.is_empty() && cat.parent_v2 == parent_id);
        if !matches || cat.id == "lost-and-found" || cat.id == parent_id {
            continue;
        }
        nodes.push(Node {
            kind: Kind::Category,
            id: cat.id.clone(),
            name: cat.name.clone(),
            description: cat.description.clone(),
            icon: cat.icon.clone(),
            weight: cat.weight,
            keywords: cat.keywords.clone(),
            children: Vec::new(),
            is_root_category: cat.is_root,
        });
        let idx = nodes.len() - 1;
        nodes[parent].children.push(idx);
        fill(nodes, idx, cats, plugins, depth + 1);
    }

    if !parent_id.is_empty() {
        for plugin in plugins {
            if plugin.parent_category == parent_id || plugin.parent_category_v2 == parent_id {
                nodes.push(Node {
                    kind: Kind::Module,
                    id: plugin.id.clone(),
                    name: plugin.name.clone(),
                    description: plugin.description.clone(),
                    icon: plugin.icon.clone(),
                    weight: plugin.weight,
                    keywords: plugin.keywords.clone(),
                    children: Vec::new(),
                    is_root_category: false,
                });
                let idx = nodes.len() - 1;
                nodes[parent].children.push(idx);
            }
        }
    }

    let mut children = std::mem::take(&mut nodes[parent].children);
    children.sort_by_key(|&c| nodes[c].weight);
    nodes[parent].children = children;
}

fn has_modules(nodes: &[Node], idx: usize) -> bool {
    match nodes[idx].kind {
        Kind::Module | Kind::Native => true,
        Kind::Category => nodes[idx].children.iter().any(|&c| has_modules(nodes, c)),
    }
}

/// Drops categories that ended up without any module (nothing installed for them).
fn prune(nodes: &mut Vec<Node>, idx: usize) {
    let children = nodes[idx].children.clone();
    let kept: Vec<usize> = children
        .into_iter()
        .filter(|&c| has_modules(nodes, c))
        .collect();
    for &c in &kept {
        prune(nodes, c);
    }
    nodes[idx].children = kept;
}

impl Model {
    /// All launchable entries below `idx` (for search).
    pub fn leaves(&self, idx: usize, out: &mut Vec<usize>) {
        for &c in &self.nodes[idx].children {
            match self.nodes[c].kind {
                Kind::Category => self.leaves(c, out),
                _ => out.push(c),
            }
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind != Kind::Category && n.id == id)
    }

    pub fn find_category(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind == Kind::Category && n.id == id)
    }

    /// Path of category nodes from the top level down to the one holding `idx`.
    pub fn category_path_of(&self, target: usize) -> Vec<usize> {
        fn walk(model: &Model, at: usize, target: usize, path: &mut Vec<usize>) -> bool {
            for &c in &model.nodes[at].children {
                if c == target {
                    return true;
                }
                if model.nodes[c].kind == Kind::Category {
                    path.push(c);
                    if walk(model, c, target, path) {
                        return true;
                    }
                    path.pop();
                }
            }
            false
        }
        let mut path = Vec::new();
        walk(self, self.top, target, &mut path);
        path
    }

    pub fn matches(&self, idx: usize, query: &str) -> bool {
        let node = &self.nodes[idx];
        let hay = format!(
            "{}\u{200B}{}\u{200B}{}",
            node.name.to_lowercase(),
            node.description.to_lowercase(),
            node.keywords.join("\u{200B}")
        );
        query.split_whitespace().all(|word| hay.contains(word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native;
    use crate::pages_wiring;
    use std::path::PathBuf;

    #[test]
    fn standalone_plasma_free_discovery_includes_all_core_modules() {
        // Zero KDE .so plugins discovered (simulates QT_PLUGIN_PATH=/nonexistent on standalone Arch/ARM64)
        let discovered = crate::plugins::find_plugins_in_roots(&[PathBuf::from("/nonexistent-qt6-plugins")]);
        assert!(discovered.is_empty());

        let model = build_with_plugins("handset", discovered, native::nodes());

        // "About this System" must be pinned prominently at the top level of the main list
        let top_ids: Vec<&str> = model.nodes[model.top]
            .children
            .iter()
            .map(|&i| model.nodes[i].id.as_str())
            .collect();
        assert_eq!(
            top_ids.first().copied(),
            Some("native:system"),
            "About this System must be pinned first at top level: {top_ids:?}"
        );

        let required = [
            "native:system",
            "native:themes",
            "kcm_lookandfeel",
            "kcm_mobile_homescreen",
            "native:shell",
            "kcm_mobile_wifi",
            "kcm_cellular_network",
            "kcm_mobile_hotspot",
            "kcm_bluetooth",
            "kcm_pulseaudio",
            "kcm_kscreen",
            "kcm_mobile_power",
            "kcm_plasmakeyboard",
            "kcm_notifications",
            "kcm_clock",
            "kcm_regionandlang",
            "kcm_users",
            "kcm_disks",
            "kcm_componentchooser",
            "kcm_mobile_info",
        ];

        for id in required {
            assert!(
                model.find_by_id(id).is_some(),
                "Expected standalone module '{id}' to be present without KDE plugins"
            );
            assert!(
                pages_wiring::module_id_to_detail(id).is_some(),
                "Expected standalone module '{id}' to route to a native detail page"
            );
        }

        // Verify zero duplicate leaf IDs
        let mut leaves = Vec::new();
        model.leaves(model.top, &mut leaves);
        let mut seen = HashSet::new();
        for idx in leaves {
            let id = &model.nodes[idx].id;
            assert!(seen.insert(id.clone()), "Duplicate module ID in standalone model: {id}");
        }
    }

    #[test]
    fn merges_discovered_kde_plugins_without_duplicates() {
        let fake_kde = vec![
            Plugin {
                id: "kcm_mobile_wifi".into(),
                name: "KDE Wi-Fi".into(),
                description: "From KDE plugin".into(),
                icon: "network-wireless".into(),
                keywords: vec!["wifi".into()],
                parent_category: "network".into(),
                parent_category_v2: String::new(),
                weight: 5,
                form_factors: vec!["handset".into()],
                only_platforms: Vec::new(),
                hidden: false,
                path: PathBuf::from("/usr/lib/qt6/plugins/plasma/kcms/kcm_mobile_wifi.so"),
            },
            Plugin {
                id: "kcm_custom_extra".into(),
                name: "Custom Extra".into(),
                description: "Extra KDE module".into(),
                icon: "preferences-system".into(),
                keywords: vec!["extra".into()],
                parent_category: "system-administration".into(),
                parent_category_v2: String::new(),
                weight: 50,
                form_factors: vec!["handset".into()],
                only_platforms: Vec::new(),
                hidden: false,
                path: PathBuf::from("/usr/lib/qt6/plugins/plasma/kcms/kcm_custom_extra.so"),
            },
        ];

        let model = build_with_plugins("handset", fake_kde, native::nodes());
        let wifi_idx = model.find_by_id("kcm_mobile_wifi").expect("wifi exists");
        assert_eq!(model.nodes[wifi_idx].name, "KDE Wi-Fi");
        assert!(model.find_by_id("kcm_custom_extra").is_some());
        assert!(model.find_by_id("kcm_bluetooth").is_some());

        let mut leaves = Vec::new();
        model.leaves(model.top, &mut leaves);
        let wifi_count = leaves.iter().filter(|&&i| model.nodes[i].id == "kcm_mobile_wifi").count();
        assert_eq!(wifi_count, 1, "kcm_mobile_wifi must not be duplicated");
    }
}
