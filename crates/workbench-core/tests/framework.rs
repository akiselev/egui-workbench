use egui_workbench_core::prelude::*;
use egui_workbench_core::{ActionSource, keys};

const CONNECTED: ContextKey<bool> = ContextKey::new("test.connected");
const KIND: ContextKey<String> = ContextKey::new("test.kind");
const COUNT: Setting<u32> = Setting::new("test.count");
const ADD: Action<u32> = Action::new("test.add");

#[derive(Default)]
struct App {
    value: u32,
}

#[test]
fn context_expressions_compose() {
    let mut store = ContextStore::default();
    store.set(CONNECTED, true);
    store.set(KIND, "order".to_owned());

    let enabled = CONNECTED.eq(true) & KIND.eq("order".to_owned());
    assert!(store.evaluate(&enabled));
    assert!(!store.evaluate(&(!enabled)));
}

#[test]
fn invocation_encoding_errors_instead_of_substituting_null() {
    // JSON objects require string keys; tuple keys cannot be converted, so encoding fails.
    let bad: Action<std::collections::BTreeMap<(u32, u32), u32>> = Action::new("test.bad.args");
    let bad_args: std::collections::BTreeMap<(u32, u32), u32> = [((1, 2), 3)].into();
    let invocation = ActionInvocation::new(bad, bad_args);
    assert!(
        invocation.is_err(),
        "encoding must fail, not substitute null"
    );

    let invocation = ActionInvocation::new(ADD, 7).unwrap();
    assert_eq!(invocation.arguments, serde_json::json!(7));
}

#[test]
fn typed_actions_round_trip_through_erased_registry() {
    let mut registry = ActionRegistry::<App>::default();
    registry.register(ADD, ActionMetadata::new("Add"), |app, amount, _cx| {
        app.value += amount;
        Ok(())
    });

    let contexts = ContextStore::default();
    let mut app = App::default();
    let mut cx = ActionContext::default();
    let invocation = ActionInvocation::new(ADD, 7)
        .unwrap()
        .from_source(ActionSource::Agent);

    registry
        .invoke(&mut app, &contexts, invocation, &mut cx)
        .unwrap();
    assert_eq!(app.value, 7);
}

#[test]
fn settings_are_typed_at_the_edge() {
    let mut settings = SettingStore::default();
    settings.set(COUNT, 42);
    assert_eq!(settings.get(COUNT), Some(42));
}

#[test]
fn keymap_detects_conflicts_and_respects_context() {
    let mut keymap = Keymap::default();
    keymap.add(KeyBinding::new(keys::primary("K"), "one").when(CONNECTED.eq(true)));
    keymap.add(KeyBinding::new(keys::primary("K"), "two").when(CONNECTED.eq(true)));
    assert_eq!(keymap.conflicts().len(), 1);

    let mut contexts = ContextStore::default();
    contexts.set(CONNECTED, true);
    let matches: Vec<_> = keymap.matching(&keys::primary("K"), &contexts).collect();
    assert_eq!(matches.len(), 2);
}

#[test]
fn navigation_history_tracks_back_and_forward() {
    let a = PaneRef::singleton("a");
    let b = PaneRef::singleton("b");
    let mut history = NavigationHistory::default();
    history.visit(a.clone());
    history.visit(b.clone());
    assert_eq!(history.back(), Some(a));
    assert_eq!(history.forward(), Some(b));
}

#[test]
fn property_revision_changes_on_mutation() {
    let value = Property::new(1_u32);
    let revision = value.revision();
    value.update(|value| *value += 1);
    assert_eq!(value.get(), 2);
    assert!(value.revision() > revision);
}

#[test]
fn invalid_action_arguments_are_classified_separately_from_handler_failures() {
    let mut registry = ActionRegistry::<App>::default();
    registry.register(ADD, ActionMetadata::new("Add"), |_app, _amount, _cx| Ok(()));
    let invocation = ActionInvocation::raw(ADD.id(), serde_json::json!("not a number"))
        .from_source(ActionSource::Agent);
    let error = registry
        .invoke(
            &mut App::default(),
            &ContextStore::default(),
            invocation,
            &mut ActionContext::default(),
        )
        .unwrap_err();
    assert!(matches!(
        error,
        egui_workbench_core::ActionError::InvalidArguments { .. }
    ));
}

#[test]
fn action_handlers_receive_invocation_source_and_services() {
    #[derive(Debug)]
    struct Multiplier(u32);

    let services = ServiceRegistry::default();
    services.insert(Multiplier(3));
    let mut registry = ActionRegistry::<App>::default();
    registry.register(ADD, ActionMetadata::new("Add"), |app, amount, cx| {
        assert_eq!(cx.source, ActionSource::Agent);
        let multiplier = cx
            .service::<Multiplier>()
            .map_err(|error| error.to_string())?;
        app.value += amount * multiplier.0;
        Ok(())
    });

    let mut app = App::default();
    registry
        .invoke(
            &mut app,
            &ContextStore::default(),
            ActionInvocation::new(ADD, 4)
                .unwrap()
                .from_source(ActionSource::Agent),
            &mut ActionContext::with_services(services),
        )
        .unwrap();
    assert_eq!(app.value, 12);
}

#[test]
fn failed_undo_stays_available_for_retry() {
    use egui_workbench_core::FnUndoCommand;
    let mut stack = UndoStack::default();
    stack.push(FnUndoCommand::new(
        "unstable",
        |_app: &mut App| Err("blocked".into()),
        |_app| Ok(()),
    ));
    assert_eq!(stack.undo_title(), Some("unstable"));
    assert_eq!(stack.undo(&mut App::default()).unwrap_err(), "blocked");
    assert_eq!(stack.undo_title(), Some("unstable"));
    assert_eq!(stack.redo_title(), None);
}

#[test]
fn selection_primary_is_always_a_member_of_the_selection() {
    let a = ObjectRef::new("order", "1");
    let b = ObjectRef::new("order", "2");
    let missing = ObjectRef::new("order", "99");
    let mut selection = Selection::default();
    selection.set_many(vec![a.clone(), b], Some(missing));
    assert_eq!(selection.primary(), Some(&a));
}

#[test]
fn logical_primary_and_physical_modifiers_match_input_without_alias_collisions() {
    let primary_binding = KeyStroke::new("K").primary();
    let ctrl_binding = KeyStroke::new("K").ctrl();
    let cmd_binding = KeyStroke::new("K").command();

    let windows_ctrl = KeyStroke {
        key: "K".into(),
        modifiers: KeyModifiers {
            primary: true,
            control: true,
            ..KeyModifiers::default()
        },
    };
    let mac_command = KeyStroke {
        key: "K".into(),
        modifiers: KeyModifiers {
            primary: true,
            command: true,
            ..KeyModifiers::default()
        },
    };

    assert!(primary_binding.matches_input(&windows_ctrl));
    assert!(ctrl_binding.matches_input(&windows_ctrl));
    assert!(!cmd_binding.matches_input(&windows_ctrl));
    assert!(primary_binding.matches_input(&mac_command));
    assert!(cmd_binding.matches_input(&mac_command));
    assert!(!ctrl_binding.matches_input(&mac_command));
}

#[test]
fn task_terminal_state_cannot_be_overwritten_by_late_completion() {
    let tasks = TaskManager::default();
    let reporter = tasks.create("cancel me", true);
    reporter.start();
    reporter.cancel();
    reporter.succeed();
    reporter.fail("late error");
    assert_eq!(reporter.snapshot().state, TaskState::Cancelled);

    let completed = tasks.create("done", true);
    completed.start();
    completed.succeed();
    completed.cancel();
    completed.progress(0.1);
    assert_eq!(completed.snapshot().state, TaskState::Succeeded);
    assert_eq!(completed.snapshot().progress, Some(1.0));
}

#[test]
fn keymap_conflicts_include_primary_aliases() {
    let mut keymap = Keymap::default();
    keymap.add(KeyBinding::new(
        KeySequence::single(KeyStroke::new("K").primary()),
        "a",
    ));
    keymap.add(KeyBinding::new(
        KeySequence::single(KeyStroke::new("K").ctrl()),
        "b",
    ));
    assert_eq!(keymap.conflicts().len(), 1);
}
