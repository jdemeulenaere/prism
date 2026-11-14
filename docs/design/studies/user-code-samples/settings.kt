// A settings form: two validated text fields, switches, a confirmation dialog and a theme
// toggle. The ViewModel holds one immutable state object and replaces it with `copy`.
package samples.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewmodel.compose.viewModel

private const val MaxNameLength = 30
private val EmailPattern = Regex("[^@\\s]+@[^@\\s]+\\.[^@\\s]+")

data class SettingsUiState(
    val displayName: String = "",
    val email: String = "",
    val notifications: Boolean = true,
    val weeklyDigest: Boolean = false,
    val darkTheme: Boolean = false,
) {
    val displayNameError: String?
        get() = when {
            displayName.isBlank() -> "Enter a name"
            displayName.length > MaxNameLength -> "Use at most $MaxNameLength characters"
            else -> null
        }

    val emailError: String?
        get() = if (email.isEmpty() || EmailPattern.matches(email)) null else "Enter a valid email"

    val isValid: Boolean get() = displayNameError == null && emailError == null
}

class SettingsViewModel : ViewModel() {
    var uiState by mutableStateOf(SettingsUiState())
        private set

    private var saved by mutableStateOf(SettingsUiState())

    val canSave: Boolean get() = uiState.isValid && uiState != saved

    fun onDisplayNameChange(name: String) {
        uiState = uiState.copy(displayName = name)
    }

    fun onEmailChange(email: String) {
        uiState = uiState.copy(email = email.trim())
    }

    fun onNotificationsChange(enabled: Boolean) {
        uiState = uiState.copy(
            notifications = enabled,
            weeklyDigest = enabled && uiState.weeklyDigest,
        )
    }

    fun onWeeklyDigestChange(enabled: Boolean) {
        uiState = uiState.copy(weeklyDigest = enabled)
    }

    fun onDarkThemeChange(enabled: Boolean) {
        uiState = uiState.copy(darkTheme = enabled)
    }

    fun save() {
        if (uiState.isValid) saved = uiState
    }

    fun reset() {
        uiState = SettingsUiState(darkTheme = uiState.darkTheme)
        saved = uiState
    }
}

@Composable
fun SettingsApp(viewModel: SettingsViewModel = viewModel { SettingsViewModel() }) {
    val state = viewModel.uiState
    MaterialTheme(colorScheme = if (state.darkTheme) darkColorScheme() else lightColorScheme()) {
        Surface(modifier = Modifier.fillMaxSize()) {
            SettingsScreen(
                state = state,
                canSave = viewModel.canSave,
                onDisplayNameChange = viewModel::onDisplayNameChange,
                onEmailChange = viewModel::onEmailChange,
                onNotificationsChange = viewModel::onNotificationsChange,
                onWeeklyDigestChange = viewModel::onWeeklyDigestChange,
                onDarkThemeChange = viewModel::onDarkThemeChange,
                onSave = viewModel::save,
                onReset = viewModel::reset,
            )
        }
    }
}

@Composable
fun SettingsScreen(
    state: SettingsUiState,
    canSave: Boolean,
    onDisplayNameChange: (String) -> Unit,
    onEmailChange: (String) -> Unit,
    onNotificationsChange: (Boolean) -> Unit,
    onWeeklyDigestChange: (Boolean) -> Unit,
    onDarkThemeChange: (Boolean) -> Unit,
    onSave: () -> Unit,
    onReset: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var showResetDialog by remember { mutableStateOf(false) }

    Column(
        modifier = modifier.verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Profile", style = MaterialTheme.typography.titleMedium)
        ValidatedTextField(
            value = state.displayName,
            onValueChange = onDisplayNameChange,
            label = "Display name",
            error = state.displayNameError,
        )
        ValidatedTextField(
            value = state.email,
            onValueChange = onEmailChange,
            label = "Email",
            error = state.emailError,
        )
        HorizontalDivider()
        Text("Preferences", style = MaterialTheme.typography.titleMedium)
        SwitchRow("Notifications", state.notifications, onNotificationsChange)
        SwitchRow(
            title = "Weekly digest",
            checked = state.weeklyDigest,
            onCheckedChange = onWeeklyDigestChange,
            enabled = state.notifications,
        )
        SwitchRow("Dark theme", state.darkTheme, onDarkThemeChange)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = onSave, enabled = canSave) {
                Text("Save")
            }
            OutlinedButton(onClick = { showResetDialog = true }) {
                Text("Reset")
            }
        }
    }

    if (showResetDialog) {
        AlertDialog(
            onDismissRequest = { showResetDialog = false },
            title = { Text("Reset settings?") },
            text = { Text("Your name, email and preferences will be cleared.") },
            confirmButton = {
                TextButton(
                    onClick = {
                        showResetDialog = false
                        onReset()
                    },
                ) {
                    Text("Reset")
                }
            },
            dismissButton = {
                TextButton(onClick = { showResetDialog = false }) {
                    Text("Cancel")
                }
            },
        )
    }
}

@Composable
fun ValidatedTextField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    error: String?,
    modifier: Modifier = Modifier,
) {
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier.fillMaxWidth(),
        label = { Text(label) },
        isError = error != null,
        supportingText = { if (error != null) Text(error) },
        singleLine = true,
    )
}

@Composable
fun SwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .toggleable(
                value = checked,
                enabled = enabled,
                role = Role.Switch,
                onValueChange = onCheckedChange,
            )
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

fun main() = application {
    Window(onCloseRequest = ::exitApplication, title = "Settings") {
        SettingsApp()
    }
}
