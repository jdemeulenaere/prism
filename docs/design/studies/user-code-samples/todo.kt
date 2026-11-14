// A todo list: add, toggle, remove and filter items, with a count of the items left. The
// state lives in a ViewModel, as in the "State in Jetpack Compose" codelab: an observable
// list of items, each holding its own `done` state.
package samples.todo

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewmodel.compose.viewModel

class TodoItem(val id: Int, val title: String, initialDone: Boolean = false) {
    var done by mutableStateOf(initialDone)
}

enum class TodoFilter(val label: String) {
    All("All"),
    Active("Active"),
    Done("Done");

    fun shows(item: TodoItem): Boolean = when (this) {
        All -> true
        Active -> !item.done
        Done -> item.done
    }
}

class TodoViewModel : ViewModel() {
    private val _todos = mutableStateListOf<TodoItem>()
    val todos: List<TodoItem> get() = _todos

    var filter by mutableStateOf(TodoFilter.All)
        private set

    val visibleTodos: List<TodoItem> get() = _todos.filter { filter.shows(it) }
    val itemsLeft: Int get() = _todos.count { !it.done }

    private var nextId = 1

    fun add(title: String) {
        val trimmed = title.trim()
        if (trimmed.isEmpty()) return
        _todos.add(TodoItem(nextId++, trimmed))
    }

    fun toggle(item: TodoItem) {
        item.done = !item.done
    }

    fun remove(item: TodoItem) {
        _todos.remove(item)
    }

    fun clearCompleted() {
        _todos.removeAll { it.done }
    }

    fun select(filter: TodoFilter) {
        this.filter = filter
    }
}

@Composable
fun TodoScreen(viewModel: TodoViewModel = viewModel { TodoViewModel() }) {
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        TodoInput(onAdd = viewModel::add)
        FilterRow(selected = viewModel.filter, onSelect = viewModel::select)
        LazyColumn(modifier = Modifier.weight(1f)) {
            items(viewModel.visibleTodos, key = { it.id }) { todo ->
                TodoRow(
                    todo = todo,
                    onToggle = { viewModel.toggle(todo) },
                    onRemove = { viewModel.remove(todo) },
                )
            }
        }
        TodoFooter(itemsLeft = viewModel.itemsLeft, onClearCompleted = viewModel::clearCompleted)
    }
}

@Composable
fun TodoInput(onAdd: (String) -> Unit, modifier: Modifier = Modifier) {
    var text by remember { mutableStateOf("") }
    Row(modifier = modifier, verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            modifier = Modifier.weight(1f),
            placeholder = { Text("What needs to be done?") },
            singleLine = true,
        )
        Spacer(Modifier.width(8.dp))
        Button(
            onClick = {
                onAdd(text)
                text = ""
            },
            enabled = text.isNotBlank(),
        ) {
            Text("Add")
        }
    }
}

@Composable
fun FilterRow(
    selected: TodoFilter,
    onSelect: (TodoFilter) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier = modifier, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TodoFilter.entries.forEach { filter ->
            FilterChip(
                selected = filter == selected,
                onClick = { onSelect(filter) },
                label = { Text(filter.label) },
            )
        }
    }
}

@Composable
fun TodoRow(
    todo: TodoItem,
    onToggle: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier = modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Checkbox(checked = todo.done, onCheckedChange = { onToggle() })
        Text(
            text = todo.title,
            modifier = Modifier.weight(1f),
            textDecoration = if (todo.done) TextDecoration.LineThrough else null,
        )
        IconButton(onClick = onRemove) {
            Icon(Icons.Default.Delete, contentDescription = "Remove")
        }
    }
}

@Composable
fun TodoFooter(itemsLeft: Int, onClearCompleted: () -> Unit, modifier: Modifier = Modifier) {
    Row(modifier = modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            text = if (itemsLeft == 1) "1 item left" else "$itemsLeft items left",
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onClearCompleted) {
            Text("Clear completed")
        }
    }
}

fun main() = application {
    Window(onCloseRequest = ::exitApplication, title = "Todo") {
        MaterialTheme {
            TodoScreen()
        }
    }
}
