package gh.moneytrack.app.accounts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.FieldProblem
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.kindName
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind

/** Opens one account: what it is called, what kind, its currency and what it holds today. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun NewAccountScreen(viewModel: NewAccountViewModel, onOpened: (AccountDto) -> Unit, onBack: () -> Unit) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    LaunchedEffect(state.opened) { state.opened?.let(onOpened) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("New account") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier
                .padding(padding)
                .fillMaxSize()
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            Column {
                TextField(
                    value = state.fields.name,
                    onValueChange = viewModel::setName,
                    label = { Text("Name") },
                    isError = AccountField.NAME in state.problems,
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Words,
                        imeAction = ImeAction.Next,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                FieldProblem(state.problems[AccountField.NAME])
            }

            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                Text("Kind", style = MaterialTheme.typography.labelLarge, modifier = Modifier.semantics { heading() })
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
                    AccountKind.entries.forEach { kind ->
                        FilterChip(
                            selected = state.fields.kind == kind,
                            onClick = { viewModel.setKind(kind) },
                            label = { Text(kindName(kind)) },
                        )
                    }
                }
            }

            Column {
                TextField(
                    value = state.fields.currency,
                    onValueChange = viewModel::setCurrency,
                    label = { Text("Currency") },
                    isError = AccountField.CURRENCY in state.problems,
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Characters,
                        imeAction = ImeAction.Next,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                FieldProblem(state.problems[AccountField.CURRENCY])
            }

            Column {
                TextField(
                    value = state.fields.opening,
                    onValueChange = viewModel::setOpening,
                    label = { Text("What it holds today") },
                    placeholder = { Text("0") },
                    isError = AccountField.OPENING in state.problems,
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { viewModel.save() }),
                    modifier = Modifier.fillMaxWidth(),
                )
                val openingProblem = state.problems[AccountField.OPENING]
                if (openingProblem != null) {
                    FieldProblem(openingProblem)
                } else {
                    Text(
                        "Leave it empty for zero. A card already owing starts below zero, like -150.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MoneytrackTheme.palette.inkSecondary,
                        modifier = Modifier.padding(top = Spacing.C1),
                    )
                }
            }

            state.saveFailure?.let { failure ->
                Text(
                    failure,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyMedium,
                    // Said aloud as it appears, so a TalkBack user learns the save did nothing.
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            Button(
                onClick = viewModel::save,
                enabled = !state.isSaving,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.secondary,
                    contentColor = MaterialTheme.colorScheme.onSecondary,
                ),
            ) { Text(if (state.isSaving) "Opening" else "Open account") }
        }
    }
}
