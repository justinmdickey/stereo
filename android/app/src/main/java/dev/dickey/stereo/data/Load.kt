package dev.dickey.stereo.data

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    data class Failed(val message: String) : Load<Nothing>
    data class Ready<T>(val value: T) : Load<T>
}

/** One screen's one-shot load (Home, Artists, an Artist, an Album): loading, then data or a readable error. */
class LoadViewModel<T>(private val loader: suspend () -> T) : ViewModel() {
    private val _state = MutableStateFlow<Load<T>>(Load.Loading)
    val state: StateFlow<Load<T>> = _state.asStateFlow()

    init { reload() }

    fun reload() {
        _state.value = Load.Loading
        viewModelScope.launch {
            _state.value = try {
                Load.Ready(loader())
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Load.Failed(AuthRepository.describe(e))
            }
        }
    }

    /** Re-runs the load without the spinner: the old data stays on screen and a failure keeps it. */
    fun refresh() {
        if (_state.value !is Load.Ready) return reload()
        viewModelScope.launch {
            try { _state.value = Load.Ready(loader()) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        }
    }
}
