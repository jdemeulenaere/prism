// A chat: messages arrive from a background source, the list scrolls to the newest one, a
// field sends messages, and one ViewModel is shared by the conversation and its info screen.
package samples.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Info
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch

data class Message(val id: Long, val author: String, val text: String, val sentAt: Long)

private const val Me = "You"
private const val Contact = "Ada"
private val Replies = listOf("Sounds good!", "Tell me more.", "On my way.", "Can we talk tomorrow?")

// The background source: a contact who writes every few seconds.
class ChatRepository {
    fun incomingMessages(): Flow<Message> = flow {
        var id = 1000L
        while (true) {
            delay(Random.nextLong(1500, 4000))
            emit(Message(id++, Contact, Replies.random(), System.currentTimeMillis()))
        }
    }.flowOn(Dispatchers.Default)
}

class ChatViewModel(private val repository: ChatRepository) : ViewModel() {
    private val _messages = mutableStateListOf<Message>()
    val messages: List<Message> get() = _messages

    var draft by mutableStateOf("")
        private set

    // How many messages each participant sent, the most talkative first.
    val messageCounts: List<Pair<String, Int>>
        get() = _messages.groupingBy { it.author }.eachCount()
            .toList()
            .sortedByDescending { it.second }

    private var nextId = 1L

    init {
        viewModelScope.launch {
            repository.incomingMessages().collect { message -> _messages.add(message) }
        }
    }

    fun onDraftChange(text: String) {
        draft = text
    }

    fun send() {
        val text = draft.trim()
        if (text.isEmpty()) return
        _messages.add(Message(nextId++, Me, text, System.currentTimeMillis()))
        draft = ""
    }
}

@Composable
fun ChatApp(viewModel: ChatViewModel = viewModel { ChatViewModel(ChatRepository()) }) {
    var showInfo by remember { mutableStateOf(false) }
    if (showInfo) {
        ChatInfoScreen(viewModel = viewModel, onBack = { showInfo = false })
    } else {
        ConversationScreen(viewModel = viewModel, onShowInfo = { showInfo = true })
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConversationScreen(
    viewModel: ChatViewModel,
    onShowInfo: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val messages = viewModel.messages
    val listState = rememberLazyListState()

    // Scroll to the newest message whenever one arrives.
    LaunchedEffect(messages.size) {
        if (messages.isNotEmpty()) listState.animateScrollToItem(messages.lastIndex)
    }

    Scaffold(
        modifier = modifier,
        topBar = {
            TopAppBar(
                title = { Text(Contact) },
                actions = {
                    IconButton(onClick = onShowInfo) {
                        Icon(Icons.Default.Info, contentDescription = "Conversation info")
                    }
                },
            )
        },
        bottomBar = {
            MessageInput(
                draft = viewModel.draft,
                onDraftChange = viewModel::onDraftChange,
                onSend = viewModel::send,
            )
        },
    ) { padding ->
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            items(messages, key = { it.id }) { message ->
                MessageBubble(message = message, isMine = message.author == Me)
            }
        }
    }
}

@Composable
fun MessageBubble(message: Message, isMine: Boolean, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    Row(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = if (isMine) Arrangement.End else Arrangement.Start,
    ) {
        Surface(
            color = if (isMine) colors.primaryContainer else colors.surfaceVariant,
            shape = RoundedCornerShape(16.dp),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 280.dp)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                Text(message.text)
                Text(
                    text = formatTime(message.sentAt),
                    modifier = Modifier.align(Alignment.End),
                    style = MaterialTheme.typography.labelSmall,
                )
            }
        }
    }
}

@Composable
fun MessageInput(
    draft: String,
    onDraftChange: (String) -> Unit,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier.fillMaxWidth().padding(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = draft,
            onValueChange = onDraftChange,
            modifier = Modifier.weight(1f),
            placeholder = { Text("Message") },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { onSend() }),
            singleLine = true,
        )
        IconButton(onClick = onSend, enabled = draft.isNotBlank()) {
            Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Send")
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatInfoScreen(viewModel: ChatViewModel, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Scaffold(
        modifier = modifier,
        topBar = {
            TopAppBar(
                title = { Text("Conversation info") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier.padding(padding).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = "${viewModel.messages.size} messages",
                style = MaterialTheme.typography.titleMedium,
            )
            viewModel.messageCounts.forEach { (author, count) ->
                Row(modifier = Modifier.fillMaxWidth()) {
                    Text(author, modifier = Modifier.weight(1f))
                    Text("$count")
                }
            }
            val latest = viewModel.messages.lastOrNull()
            if (latest != null) {
                Text(
                    text = "Last message at ${formatTime(latest.sentAt)}",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}

// `sentAt` as hours and minutes of the day (UTC), such as 09:05.
fun formatTime(sentAt: Long): String {
    val minutes = sentAt / 60000 % (24 * 60)
    val hh = (minutes / 60).toString().padStart(2, '0')
    val mm = (minutes % 60).toString().padStart(2, '0')
    return "$hh:$mm"
}

fun main() = application {
    Window(onCloseRequest = ::exitApplication, title = "Chat") {
        MaterialTheme {
            ChatApp()
        }
    }
}
