use crate::{DocumentId, WorkspaceId};
use std::{collections::HashMap, fmt};

pub trait UndoCommand<A>: Send {
    fn title(&self) -> &str;
    /// Revert this command.
    ///
    /// # Errors
    ///
    /// Returns an error when the application state cannot be reverted.
    fn undo(&mut self, app: &mut A) -> Result<(), String>;
    /// Reapply this command.
    ///
    /// # Errors
    ///
    /// Returns an error when the application state cannot be updated.
    fn redo(&mut self, app: &mut A) -> Result<(), String>;
}

type UndoFn<A> = Box<dyn FnMut(&mut A) -> Result<(), String> + Send>;

pub struct FnUndoCommand<A> {
    title: String,
    undo: UndoFn<A>,
    redo: UndoFn<A>,
}

impl<A> FnUndoCommand<A> {
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        undo: impl FnMut(&mut A) -> Result<(), String> + Send + 'static,
        redo: impl FnMut(&mut A) -> Result<(), String> + Send + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            undo: Box::new(undo),
            redo: Box::new(redo),
        }
    }
}

impl<A> UndoCommand<A> for FnUndoCommand<A> {
    fn title(&self) -> &str {
        &self.title
    }
    fn undo(&mut self, app: &mut A) -> Result<(), String> {
        (self.undo)(app)
    }
    fn redo(&mut self, app: &mut A) -> Result<(), String> {
        (self.redo)(app)
    }
}

pub struct UndoStack<A> {
    undo: Vec<Box<dyn UndoCommand<A>>>,
    redo: Vec<Box<dyn UndoCommand<A>>>,
    limit: usize,
}

impl<A> fmt::Debug for UndoStack<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoStack")
            .field("undo", &self.undo.len())
            .field("redo", &self.redo.len())
            .field("limit", &self.limit)
            .finish()
    }
}

impl<A> Default for UndoStack<A> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: 256,
        }
    }
}

impl<A> UndoStack<A> {
    pub fn push(&mut self, command: impl UndoCommand<A> + 'static) {
        self.redo.clear();
        self.undo.push(Box::new(command));
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Undo the most recent command, if any.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be undone.
    pub fn undo(&mut self, app: &mut A) -> Result<Option<String>, String> {
        let Some(mut command) = self.undo.pop() else {
            return Ok(None);
        };
        if let Err(error) = command.undo(app) {
            self.undo.push(command);
            return Err(error);
        }
        let title = command.title().to_owned();
        self.redo.push(command);
        Ok(Some(title))
    }

    /// Redo the most recently undone command, if any.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be redone.
    pub fn redo(&mut self, app: &mut A) -> Result<Option<String>, String> {
        let Some(mut command) = self.redo.pop() else {
            return Ok(None);
        };
        if let Err(error) = command.redo(app) {
            self.redo.push(command);
            return Err(error);
        }
        let title = command.title().to_owned();
        self.undo.push(command);
        Ok(Some(title))
    }

    #[must_use]
    pub fn undo_title(&self) -> Option<&str> {
        self.undo.last().map(|c| c.title())
    }
    #[must_use]
    pub fn redo_title(&self) -> Option<&str> {
        self.redo.last().map(|c| c.title())
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }
}

/// Undo domains prevent an editor action from sharing history with unrelated
/// workspace or application state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum UndoScope {
    #[default]
    Application,
    Workspace(WorkspaceId),
    Document(DocumentId),
    Custom(String),
}

/// Routes undo/redo to the focused semantic domain while retaining a 0.2-style
/// `push/undo/redo` convenience API for the active scope.
pub struct UndoManager<A> {
    stacks: HashMap<UndoScope, UndoStack<A>>,
    active: UndoScope,
}

impl<A> fmt::Debug for UndoManager<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoManager")
            .field("scopes", &self.stacks.len())
            .field("active", &self.active)
            .finish()
    }
}

impl<A> Default for UndoManager<A> {
    fn default() -> Self {
        Self {
            stacks: HashMap::new(),
            active: UndoScope::Application,
        }
    }
}

impl<A> UndoManager<A> {
    pub fn set_active(&mut self, scope: UndoScope) {
        self.active = scope;
    }
    #[must_use]
    pub fn active(&self) -> &UndoScope {
        &self.active
    }

    pub fn push(&mut self, command: impl UndoCommand<A> + 'static) {
        self.push_in(self.active.clone(), command);
    }

    pub fn push_in(&mut self, scope: UndoScope, command: impl UndoCommand<A> + 'static) {
        self.stacks.entry(scope).or_default().push(command);
    }

    /// Undo the most recent command in the active scope.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be undone.
    pub fn undo(&mut self, app: &mut A) -> Result<Option<String>, String> {
        self.undo_in(&self.active.clone(), app)
    }

    /// Redo the most recently undone command in the active scope.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be redone.
    pub fn redo(&mut self, app: &mut A) -> Result<Option<String>, String> {
        self.redo_in(&self.active.clone(), app)
    }

    /// Undo the most recent command in `scope`.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be undone.
    pub fn undo_in(&mut self, scope: &UndoScope, app: &mut A) -> Result<Option<String>, String> {
        self.stacks.entry(scope.clone()).or_default().undo(app)
    }

    /// Redo the most recently undone command in `scope`.
    ///
    /// # Errors
    ///
    /// Returns the command's error if it cannot be redone.
    pub fn redo_in(&mut self, scope: &UndoScope, app: &mut A) -> Result<Option<String>, String> {
        self.stacks.entry(scope.clone()).or_default().redo(app)
    }

    #[must_use]
    pub fn undo_title(&self) -> Option<&str> {
        self.stacks
            .get(&self.active)
            .and_then(UndoStack::undo_title)
    }

    #[must_use]
    pub fn redo_title(&self) -> Option<&str> {
        self.stacks
            .get(&self.active)
            .and_then(UndoStack::redo_title)
    }

    pub fn clear_scope(&mut self, scope: &UndoScope) {
        self.stacks.remove(scope);
    }
}
