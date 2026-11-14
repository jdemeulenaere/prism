// A feed: posts loaded asynchronously with loading and error states, pull to refresh, an
// image per post, and navigation to a detail screen. The ViewModel exposes a StateFlow of a
// sealed UI state and loads through a repository interface.
package samples.feed

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import coil3.compose.AsyncImage
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

data class Post(
    val id: Int,
    val author: String,
    val title: String,
    val body: String,
    val imageUrl: String,
    val likes: Int,
)

interface PostsRepository {
    suspend fun loadPosts(): List<Post>
}

private val Authors = listOf("Ada", "Grace", "Linus", "Barbara")

// Stands in for the network: slow, and failing on every third request.
class FakePostsRepository : PostsRepository {
    private var requests = 0

    override suspend fun loadPosts(): List<Post> = withContext(Dispatchers.IO) {
        delay(800)
        requests++
        if (requests % 3 == 0) throw IOException("Network unavailable")
        List(30) { index ->
            val id = index + 1
            Post(
                id = id,
                author = Authors[index % Authors.size],
                title = "Post #$id",
                body = "Everything worth knowing about topic $id. ".repeat(6).trim(),
                imageUrl = "https://picsum.photos/seed/$id/600/400",
                likes = id * 37 % 500,
            )
        }
    }
}

sealed interface FeedUiState {
    data object Loading : FeedUiState
    data class Success(val posts: List<Post>, val isRefreshing: Boolean = false) : FeedUiState
    data class Error(val message: String) : FeedUiState
}

class FeedViewModel(private val repository: PostsRepository) : ViewModel() {
    private val _uiState = MutableStateFlow<FeedUiState>(FeedUiState.Loading)
    val uiState: StateFlow<FeedUiState> = _uiState.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch {
            _uiState.update { state ->
                when (state) {
                    is FeedUiState.Success -> state.copy(isRefreshing = true)
                    else -> FeedUiState.Loading
                }
            }
            _uiState.value = try {
                FeedUiState.Success(repository.loadPosts())
            } catch (e: IOException) {
                FeedUiState.Error(e.message ?: "Something went wrong")
            }
        }
    }

    fun findPost(id: Int): Post? =
        (uiState.value as? FeedUiState.Success)?.posts?.firstOrNull { it.id == id }
}

@Composable
fun FeedApp(viewModel: FeedViewModel = viewModel { FeedViewModel(FakePostsRepository()) }) {
    val navController = rememberNavController()
    NavHost(navController = navController, startDestination = "feed") {
        composable("feed") {
            FeedScreen(
                viewModel = viewModel,
                onPostClick = { post -> navController.navigate("post/${post.id}") },
            )
        }
        composable(
            route = "post/{postId}",
            arguments = listOf(navArgument("postId") { type = NavType.IntType }),
        ) { backStackEntry ->
            val postId = backStackEntry.arguments?.getInt("postId")
            PostDetailScreen(
                post = postId?.let { viewModel.findPost(it) },
                onBack = { navController.popBackStack() },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FeedScreen(
    viewModel: FeedViewModel,
    onPostClick: (Post) -> Unit,
    modifier: Modifier = Modifier,
) {
    val uiState by viewModel.uiState.collectAsState()
    Scaffold(
        modifier = modifier,
        topBar = { TopAppBar(title = { Text("Feed") }) },
    ) { padding ->
        Box(
            modifier = Modifier.fillMaxSize().padding(padding),
            contentAlignment = Alignment.Center,
        ) {
            when (val state = uiState) {
                FeedUiState.Loading -> CircularProgressIndicator()
                is FeedUiState.Error -> ErrorMessage(state.message, onRetry = viewModel::refresh)
                is FeedUiState.Success -> PullToRefreshBox(
                    isRefreshing = state.isRefreshing,
                    onRefresh = viewModel::refresh,
                ) {
                    PostList(posts = state.posts, onPostClick = onPostClick)
                }
            }
        }
    }
}

@Composable
fun PostList(posts: List<Post>, onPostClick: (Post) -> Unit, modifier: Modifier = Modifier) {
    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(posts, key = { it.id }) { post ->
            PostCard(post = post, onClick = { onPostClick(post) })
        }
    }
}

@Composable
fun PostCard(post: Post, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Card(onClick = onClick, modifier = modifier.fillMaxWidth()) {
        AsyncImage(
            model = post.imageUrl,
            contentDescription = null,
            modifier = Modifier.fillMaxWidth().height(180.dp),
            contentScale = ContentScale.Crop,
        )
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(post.title, style = MaterialTheme.typography.titleMedium)
            Text(
                text = "${post.author} · ${post.likes} likes",
                style = MaterialTheme.typography.labelMedium,
            )
            Text(
                text = post.body,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
fun ErrorMessage(message: String, onRetry: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier.padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(message, color = MaterialTheme.colorScheme.error)
        Button(onClick = onRetry) {
            Text("Retry")
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PostDetailScreen(post: Post?, onBack: () -> Unit, modifier: Modifier = Modifier) {
    Scaffold(
        modifier = modifier,
        topBar = {
            TopAppBar(
                title = { Text(post?.title ?: "Post") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
            )
        },
    ) { padding ->
        if (post == null) {
            Box(
                modifier = Modifier.fillMaxSize().padding(padding),
                contentAlignment = Alignment.Center,
            ) {
                Text("This post is no longer available")
            }
        } else {
            Column(modifier = Modifier.padding(padding).verticalScroll(rememberScrollState())) {
                AsyncImage(
                    model = post.imageUrl,
                    contentDescription = null,
                    modifier = Modifier.fillMaxWidth().height(240.dp),
                    contentScale = ContentScale.Crop,
                )
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text("By ${post.author}", style = MaterialTheme.typography.labelLarge)
                    Text(post.body, style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
    }
}

fun main() = application {
    Window(onCloseRequest = ::exitApplication, title = "Feed") {
        MaterialTheme {
            FeedApp()
        }
    }
}
