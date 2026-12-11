package dev.dickey.stereo.data

import dev.dickey.stereo.api.SearchResult
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.map

sealed interface SearchUi {
    data object Idle : SearchUi
    data object Searching : SearchUi
    data class Results(val result: SearchResult) : SearchUi
    data class Failed(val message: String) : SearchUi
}

/** Debounced search: waits for the typing to pause, drops stale queries, ignores blank text. */
@OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
fun searchFlow(
    queries: Flow<String>,
    debounceMs: Long = 300,
    search: suspend (String) -> SearchResult,
): Flow<SearchUi> =
    queries.map { it.trim() }
        .debounce(debounceMs)
        .distinctUntilChanged()
        .flatMapLatest { q ->
            if (q.isEmpty()) {
                flow { emit(SearchUi.Idle) }
            } else {
                flow {
                    emit(SearchUi.Searching)
                    try {
                        emit(SearchUi.Results(search(q)))
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        emit(SearchUi.Failed(AuthRepository.describe(e)))
                    }
                }
            }
        }
