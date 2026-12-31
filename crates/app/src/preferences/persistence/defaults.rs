use super::*;

impl Default for UiPreferences {
    // sarah-allow(large_function): one struct literal naming every preference's default, a pure data table
    fn default() -> Self {
        Self {
            version: 2,
            setup_completed: false,
            welcome_seen: false,
            last_seen_version: None,
            expanded: HashMap::new(),
            history_expanded: HashMap::new(),
            terminal_styles: HashMap::new(),
            project_styles: HashMap::new(),
            vnc_paste_shortcut: VncPasteShortcut::default(),
            type_ahead: crate::preferences::TypeAhead::default(),
            long_command_notice_secs: 0,
            flow_stall_minutes: 10,
            quick_terminal: super::QuickTerminalPrefs::default(),
            dictation: super::DictationPrefs::default(),
            tool: SidebarTool::Explorer,
            visible: true,
            ide_mode: true,
            ide_terminal_collapsed: false,
            ide_sidebars_full_height: true,
            named_layouts: HashMap::new(),
            active_layout: None,
            left_visible: true,
            left_agents: false,
            left_tool: None,
            right_projects: false,
            left_tool_pins: ["Projects", "Explorer", "Agents", "Chats", "Git", "Swarm"]
                .map(str::to_owned)
                .to_vec(),
            right_tool_pins: super::DEFAULT_RIGHT_PINS.map(str::to_owned).to_vec(),
            right_pins_migrated: true,
            track_pin_migrated: true,
            width: DEFAULT_SIDEBAR_WIDTH,
            agents_tab: AgentsTab::NeedsAttention,
            agents_search: String::new(),
            agents_filter: String::new(),
            agents_state: AgentStateFilter::All,
            agents_collapsed: HashSet::new(),
            pinned_agent_sessions: HashSet::new(),
            show_ignored: false,
            explorer_autoreveal: false,
            explorer_flat_folders: false,
            explorer_view: ExplorerView::default(),
            explorer_bookmarks: Vec::new(),
            explorer_search_mode: ExplorerSearchMode::Names,
            explorer_include: String::new(),
            explorer_exclude: String::new(),
            explorer_match_case: false,
            explorer_whole_word: false,
            explorer_regex: false,
            git_view_list: false,
            diff_options: crate::diff::DiffOptions::default(),
            diff_file_tree: false,
            commit_messages: Vec::new(),
            info_process_open: true,
            info_resources_open: true,
            info_show_system: true,
            typography_migrated: false,
            attention_migrated: false,
            keymap_migrated: false,
            keymap_rename_migrated: false,
            ide_strip_migrated: false,
            markdown_modes: HashMap::new(),
            hidden_projects: HashSet::new(),
            project_sort: ProjectSort::NameAsc,
            project_order: Vec::new(),
            project_filter: String::new(),
            project_activity: HashMap::new(),
            history_sort: HistorySort::LatestActivity,
            history_filter: String::new(),
            task_agent_command: String::new(),
            task_bases: HashMap::new(),
            task_setup_commands: HashMap::new(),
            agent_presets: Vec::new(),
            agent_launch_recent: Vec::new(),
            hosts_filter: String::new(),
            hosts_collapsed: HashSet::new(),
            hosts_recent_first: false,
            quota_alerts: Default::default(),
            agent_device_control: false,
            skipped_update_version: None,
            automatic_windows_update_install: false,
            recent_native_files: Vec::new(),
            pinned_native_files: HashSet::new(),
            lsp_trust: HashMap::new(),
            enabled_plugins: std::collections::BTreeMap::new(),
            playlists: Vec::new(),
            selected_playlist: String::new(),
            player_playlists: HashMap::new(),
            player_index: HashMap::new(),
            player_volume: 0.8,
            player_shuffle: false,
            player_repeat: false,
            player_samples_seeded: false,
            player_chrome_collapsed: false,
            player_radio_mode: false,
            radio_stations: Vec::new(),
            browser: crate::browser::extras::BrowserPrefs::default(),
            editor_states: crate::preferences::EditorStates::default(),
            prompt_history: std::collections::BTreeMap::new(),
            chat_history: Default::default(),
            ide_strip_docks: StripDocks::default(),
        }
    }
}

impl UiPreferences {
    /// Migrates legacy `Track` stripe pins to `Swarm` and adds the `Swarm` pin once.
    pub(super) fn migrate_swarm_pin(&mut self) {
        for pin in self
            .left_tool_pins
            .iter_mut()
            .chain(&mut self.right_tool_pins)
        {
            if pin == "Track" {
                "Swarm".clone_into(pin);
            }
        }
        if !std::mem::replace(&mut self.track_pin_migrated, true)
            && !self.left_tool_pins.iter().any(|pin| pin == "Swarm")
        {
            self.left_tool_pins.push("Swarm".to_owned());
        }
    }
}
