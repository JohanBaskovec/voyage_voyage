package fr.johanbaskovec.voyage.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import fr.johanbaskovec.voyage.notify.Notifier
import fr.johanbaskovec.voyage.tracking.ActivityTracking
import fr.johanbaskovec.voyage.ui.theme.VoyageTheme
import kotlinx.coroutines.flow.MutableStateFlow

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()
    private val postsVm: PostsViewModel by viewModels()
    private val socialVm: SocialViewModel by viewModels()

    private val locationPermission =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            vm.refreshPermissions()
        }

    private val singlePermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            vm.refreshPermissions()
        }

    private val activityPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            vm.refreshPermissions()
            if (granted && vm.settings.value?.trackingEnabled == true) ActivityTracking.start(this)
        }

    /** Écran demandé par une notification touchée, en attente d'être ouvert. */
    private val opened = MutableStateFlow<Intent?>(null)

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        opened.value = intent
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Pas après une recréation (rotation) : l'écran est déjà le bon.
        if (savedInstanceState == null) opened.value = intent
        enableEdgeToEdge()
        setContent {
            VoyageTheme {
                val settings by vm.settings.collectAsStateWithLifecycle()
                val permissions by vm.permissions.collectAsStateWithLifecycle()
                // Écran affiché : home, devices, posts, editor, guests, threads, thread ou comments.
                var screen by rememberSaveable { mutableStateOf("home") }
                // Conversation ouverte (écran thread).
                var visitorId by rememberSaveable { mutableLongStateOf(0L) }
                // Post ouvert dans l'éditeur (null : nouveau post).
                var editing by rememberSaveable { mutableStateOf<String?>(null) }
                fun openEditor(clientId: String?) {
                    editing = clientId
                    postsVm.open(clientId)
                    screen = "editor"
                }

                // Notification touchée : on ouvre la conversation ou les commentaires.
                val toOpen by opened.collectAsStateWithLifecycle()
                LaunchedEffect(toOpen) {
                    val i = toOpen ?: return@LaunchedEffect
                    when (i.getStringExtra(Notifier.EXTRA_SCREEN)) {
                        "thread" -> {
                            visitorId = i.getLongExtra(Notifier.EXTRA_VISITOR, 0)
                            socialVm.openThread(visitorId)
                            screen = "thread"
                        }
                        "comments" -> screen = "comments"
                    }
                    opened.value = null
                }
                // Conversation ou commentaires ouverts : leur notification n'a plus lieu d'être.
                LaunchedEffect(screen, visitorId) {
                    when (screen) {
                        "thread" -> Notifier.cancelThread(this@MainActivity, visitorId)
                        "comments" -> Notifier.cancelComments(this@MainActivity)
                    }
                }

                // Les autorisations ont pu changer dans les réglages du téléphone.
                LifecycleResumeEffect(Unit) {
                    vm.refreshPermissions()
                    onPauseOrDispose { }
                }

                Scaffold(Modifier.fillMaxSize()) { padding ->
                    Box(Modifier.padding(padding)) {
                        val s = settings ?: return@Box
                        when {
                            s.username == null || s.needsLogin -> {
                                val login by vm.login.collectAsStateWithLifecycle()
                                LoginScreen(
                                    initialServer = s.serverUrl,
                                    initialUsername = s.username,
                                    sessionExpired = s.needsLogin,
                                    state = login,
                                    onLogin = vm::login,
                                )
                            }
                            screen == "devices" -> {
                                val devices by vm.devices.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                DevicesScreen(
                                    state = devices,
                                    onLoad = vm::loadDevices,
                                    onRevoke = vm::revokeDevice,
                                    onBack = { screen = "home" },
                                )
                            }
                            screen == "posts" -> {
                                val posts by postsVm.posts.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                PostsScreen(
                                    state = posts,
                                    onOpen = { openEditor(it) },
                                    onNew = { openEditor(null) },
                                    onRetry = postsVm::retrySync,
                                    onBack = { screen = "home" },
                                )
                            }
                            screen == "guests" -> {
                                val guests by socialVm.guests.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                GuestsScreen(
                                    state = guests,
                                    actions = GuestsActions(
                                        onLoad = socialVm::loadGuests,
                                        onInvite = socialVm::createInvitation,
                                        onRevokeInvitation = socialVm::revokeInvitation,
                                        onPasswordLink = socialVm::passwordLink,
                                        onSetBlocked = socialVm::setBlocked,
                                        onDismissLink = socialVm::dismissLink,
                                        onBack = { screen = "home" },
                                    ),
                                )
                            }
                            screen == "threads" -> {
                                val threads by socialVm.threads.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                ThreadsScreen(
                                    state = threads,
                                    onLoad = socialVm::loadThreads,
                                    onOpen = {
                                        visitorId = it
                                        socialVm.openThread(it)
                                        screen = "thread"
                                    },
                                    onBack = { screen = "home" },
                                )
                            }
                            screen == "thread" -> {
                                val thread by socialVm.thread.collectAsStateWithLifecycle()
                                BackHandler { screen = "threads" }
                                // Après une mort du processus, la conversation est rechargée.
                                LaunchedEffect(visitorId) {
                                    if (socialVm.thread.value?.visitorId != visitorId) socialVm.openThread(visitorId)
                                }
                                thread?.let {
                                    ThreadScreen(
                                        state = it,
                                        onReply = socialVm::reply,
                                        onBack = { screen = "threads" },
                                    )
                                }
                            }
                            screen == "comments" -> {
                                val comments by socialVm.comments.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                CommentsScreen(
                                    state = comments,
                                    myName = s.displayName ?: s.username,
                                    actions = CommentsActions(
                                        onLoad = socialVm::loadComments,
                                        onReply = socialVm::replyToComment,
                                        onDelete = socialVm::deleteComment,
                                        onOpenOnSite = { openUrl(s.serverUrl.trimEnd('/') + "/fr/p/" + it) },
                                        onDismissError = socialVm::dismissCommentError,
                                        onBack = { screen = "home" },
                                    ),
                                )
                            }
                            screen == "editor" -> {
                                val editor by postsVm.editor.collectAsStateWithLifecycle()
                                val posts by postsVm.posts.collectAsStateWithLifecycle()
                                val publication by vm.publication.collectAsStateWithLifecycle()
                                // Après une mort du processus, l'éditeur est rouvert.
                                LaunchedEffect(Unit) { if (postsVm.editor.value == null) postsVm.open(editing) }
                                editor?.let { state ->
                                    PostEditorScreen(
                                        state = state,
                                        serverUrl = posts.serverUrl,
                                        delayHours = publication.hours,
                                        actions = EditorActions(
                                            onTitle = postsVm::setTitle,
                                            onBody = postsVm::setBody,
                                            onPublishNow = postsVm::setPublishNow,
                                            onDate = postsVm::setHappenedAt,
                                            onPlace = postsVm::setPlace,
                                            onAddPhotos = postsVm::addPhotos,
                                            onCaption = postsVm::setCaption,
                                            onRemovePhoto = postsVm::removePhoto,
                                            onPhotoFirst = postsVm::movePhotoFirst,
                                            onSave = postsVm::save,
                                            onDelete = postsVm::delete,
                                            onDismissError = postsVm::dismissError,
                                            onClose = {
                                                postsVm.close()
                                                screen = "posts"
                                            },
                                        ),
                                    )
                                }
                            }
                            else -> {
                                val home by vm.home.collectAsStateWithLifecycle()
                                val publication by vm.publication.collectAsStateWithLifecycle()
                                val stats by vm.stats.collectAsStateWithLifecycle()
                                val inbox by socialVm.inbox.collectAsStateWithLifecycle()
                                // Recharge le délai et les nouveautés à chaque retour : l'autre
                                // auteur a pu changer le délai, des proches ont pu écrire.
                                LifecycleResumeEffect(Unit) {
                                    vm.loadPublication()
                                    vm.loadStats()
                                    socialVm.loadInbox()
                                    onPauseOrDispose { }
                                }
                                HomeScreen(
                                    state = home,
                                    permissions = permissions,
                                    publication = publication,
                                    stats = stats,
                                    inbox = inbox,
                                    actions = HomeActions(
                                        onTrackingChange = vm::setTracking,
                                        onModeChange = vm::setMode,
                                        onSyncNow = vm::syncNow,
                                        onPublicDelayChange = vm::setPublicDelay,
                                        onTripStartChange = vm::setTripStart,
                                        onOpenDepartements = { openUrl(s.serverUrl.trimEnd('/') + "/fr/#departements") },
                                        onRequestLocation = ::requestLocation,
                                        onRequestBackgroundLocation = ::requestBackgroundLocation,
                                        onRequestNotifications = ::requestNotifications,
                                        onRequestBatteryExemption = ::requestBatteryExemption,
                                        onRequestActivity = ::requestActivity,
                                        onOpenAppSettings = ::openAppSettings,
                                        onOpenDevices = { screen = "devices" },
                                        onOpenPosts = { screen = "posts" },
                                        onOpenMessages = { screen = "threads" },
                                        onOpenComments = { screen = "comments" },
                                        onOpenGuests = { screen = "guests" },
                                        onNewPost = { openEditor(null) },
                                        onOpenSite = { openUrl(s.serverUrl) },
                                        onLogout = vm::logout,
                                    ),
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    private fun requestLocation() {
        locationPermission.launch(
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION),
        )
    }

    /** Sur Android 11+, ouvre directement la page « Toujours autoriser ». */
    private fun requestBackgroundLocation() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            singlePermission.launch(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
        }
    }

    private fun requestActivity() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            activityPermission.launch(Manifest.permission.ACTIVITY_RECOGNITION)
        }
    }

    private fun requestNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            singlePermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    @SuppressLint("BatteryLife") // appli personnelle, installée hors Play Store
    private fun requestBatteryExemption() {
        val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
            .setData("package:$packageName".toUri())
        try {
            startActivity(intent)
        } catch (e: ActivityNotFoundException) {
            openAppSettings()
        }
    }

    private fun openAppSettings() {
        startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).setData("package:$packageName".toUri()),
        )
    }

    private fun openUrl(url: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
        } catch (e: ActivityNotFoundException) {
            // Pas de navigateur installé : rien à faire.
        }
    }
}
