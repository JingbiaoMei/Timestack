package io.github.jingbiaomei.timestack

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModel

/** The app's screens. */
sealed interface Screen {
    val key: String

    data object Home : Screen {
        override val key = "home"
    }

    /** Choosing photos and settings for something new to [make]. */
    data class New(val make: Make) : Screen {
        override val key get() = "new/${make.name}"
    }

    /** The stack or time lapse being made. */
    data object Job : Screen {
        override val key = "job"
    }

    /** A finished stack or time lapse from [History]. */
    data class Viewer(val id: String) : Screen {
        override val key get() = "viewer/$id"
    }

    data object Settings : Screen {
        override val key = "settings"
    }

    data object PhoneTest : Screen {
        override val key = "test"
    }

    data object Licenses : Screen {
        override val key = "licenses"
    }
}

/** Which screens are open, the last on top; kept across screen rotations. */
class Navigator : ViewModel() {
    val stack = mutableStateListOf<Screen>(Screen.Home)
    val current: Screen get() = stack.last()

    /** Whether the last change went deeper (for the animation). */
    var forward = true
        private set

    /** Screens closed since the composition last forgot their saved state. */
    internal val closed = mutableStateListOf<String>()

    fun go(screen: Screen) {
        if (current == screen) return
        if (stack.remove(screen)) closed.remove(screen.key)
        forward = true
        stack.add(screen)
    }

    fun back() {
        if (stack.size <= 1) return
        forward = false
        closed += stack.removeAt(stack.lastIndex).key
    }

    /** Swaps the top screen for [screen]. */
    fun replace(screen: Screen) {
        if (current == screen) return
        forward = true
        closed += stack.last().key
        stack.removeAll { it == screen }
        stack[stack.lastIndex] = screen
    }

    fun home() {
        forward = false
        while (stack.size > 1) closed += stack.removeAt(stack.lastIndex).key
    }

    /** Shows the stack being made, or the one just finished. */
    fun showJob() {
        when (val s = StackJob.state.value) {
            is StackState.Finished -> {
                home()
                go(Screen.Viewer(s.entry.id))
                StackJob.reset()
            }
            is StackState.Running, is StackState.Failed -> {
                // Over the home screen, so Back goes there.
                home()
                go(Screen.Job)
            }
            StackState.Idle -> Unit
        }
    }
}

@Composable
fun TimestackApp(nav: Navigator, testVm: TestViewModel) {
    val saved = rememberSaveableStateHolder()
    LaunchedEffect(nav.closed.toList()) {
        nav.closed.toList().forEach { if (nav.stack.none { s -> s.key == it }) saved.removeState(it) }
        nav.closed.clear()
    }
    BackHandler(enabled = nav.stack.size > 1) { nav.back() }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        AnimatedContent(
            targetState = nav.current,
            contentKey = { it.key },
            transitionSpec = {
                if (nav.forward) {
                    (slideInHorizontally { it / 8 } + fadeIn()) togetherWith fadeOut()
                } else {
                    fadeIn() togetherWith (slideOutHorizontally { it / 8 } + fadeOut())
                }
            },
            label = "screen",
        ) { screen ->
            saved.SaveableStateProvider(screen.key) {
                when (screen) {
                    Screen.Home -> HomeScreen(nav)
                    is Screen.New -> NewStackScreen(nav, screen.make)
                    Screen.Job -> JobScreen(nav)
                    is Screen.Viewer -> ViewerScreen(nav, screen.id)
                    Screen.Settings -> SettingsScreen(nav)
                    Screen.PhoneTest -> PhoneTestScreen(nav, testVm)
                    Screen.Licenses -> LicensesScreen(nav)
                }
            }
        }
    }
}
