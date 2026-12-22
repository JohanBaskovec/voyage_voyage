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
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import fr.johanbaskovec.voyage.notify.Notifier
import fr.johanbaskovec.voyage.tracking.ActivityTracking
import fr.johanbaskovec.voyage.tracking.LocationService
import fr.johanbaskovec.voyage.tracking.PermissionState
import fr.johanbaskovec.voyage.ui.theme.VoyageTheme
import kotlinx.coroutines.flow.MutableStateFlow

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()
    private val postsVm: PostsViewModel by viewModels()
    private val socialVm: SocialViewModel by viewModels()

    private val locationPermission =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            vm.refreshPermissions()
            if (PermissionState.of(this).canTrack && vm.settings.value?.trackingEnabled == true) {
                LocationService.start(this)
            }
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

    // Enregistré au niveau de l'Activity : survit à une mort du processus pendant le sélecteur photo.
    private val pickPhotos =
        registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(30)) { uris ->
            if (uris.isNotEmpty()) postsVm.addPhotos(uris)
        }

    private var pendingPhotoContactId: Long = 0L

    private val pickContactPhoto =
        registerForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
            val id = pendingPhotoContactId.takeIf { it > 0L } ?: socialVm.contact.value?.contactId ?: 0L
            pendingPhotoContactId = 0L
            if (uri != null && id > 0L) socialVm.setContactPhoto(id, uri)
        }

    /** Écran demandé par une notification touchée, en attente d'être ouvert. */
    private val opened = MutableStateFlow<Intent?>(null)

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putLong(KEY_PHOTO_CONTACT_ID, pendingPhotoContactId)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        opened.value = intent
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Fermer le panneau des réglages rapides (bouton Localisation) ne relance pas toujours onResume.
        if (hasFocus) vm.refreshPermissions()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        pendingPhotoContactId = savedInstanceState?.getLong(KEY_PHOTO_CONTACT_ID) ?: 0L
        // Pas après une recréation (rotation) : l'écran est déjà le bon.
        if (savedInstanceState == null) opened.value = intent
        enableEdgeToEdge()
        setContent {
            VoyageTheme {
                val settings by vm.settings.collectAsStateWithLifecycle()
                val permissions by vm.permissions.collectAsStateWithLifecycle()
                val loggedIn = settings != null && settings?.username != null && settings?.needsLogin == false
                // Écran affiché : home, devices, posts, editor, guests, contacts, contact, threads, thread ou comments.
                var screen by rememberSaveable { mutableStateOf("home") }
                // Conversation ouverte (écran thread) et écran de retour.
                var visitorId by rememberSaveable { mutableLongStateOf(0L) }
                var threadReturnScreen by rememberSaveable { mutableStateOf("threads") }
                // Contact ouvert (écran contact).
                var contactId by rememberSaveable { mutableLongStateOf(0L) }
                // Post ouvert dans l'éditeur (null : nouveau post).
                var editing by rememberSaveable { mutableStateOf<String?>(null) }
                // Notification touchée pendant la rédaction d'un post modifié.
                var pendingNotifScreen by rememberSaveable { mutableStateOf<String?>(null) }
                var pendingNotifVisitor by rememberSaveable { mutableLongStateOf(0L) }

                fun openEditor(clientId: String?) {
                    editing = clientId
                    postsVm.open(clientId)
                    screen = "editor"
                }

                fun applyNotificationTarget(target: String?, visitor: Long) {
                    when (target) {
                        "thread" -> {
                            visitorId = visitor
                            threadReturnScreen = "threads"
                            socialVm.openThread(visitorId)
                            screen = "thread"
                        }
                        "threads" -> screen = "threads"
                        "comments" -> screen = "comments"
                    }
                }

                // Déconnexion ou révocation : revient à l'accueil et vide les états en mémoire.
                val hasSettings = settings != null
                LaunchedEffect(hasSettings, loggedIn) {
                    if (hasSettings && !loggedIn) {
                        screen = "home"
                        pendingNotifScreen = null
                        vm.resetForLogout()
                        postsVm.resetForLogout()
                        socialVm.resetForLogout()
                    }
                }

                // Notification touchée : attend d'être connecté et ne ferme pas un brouillon sans prévenir.
                val toOpen by opened.collectAsStateWithLifecycle()
                LaunchedEffect(toOpen, loggedIn) {
                    val i = toOpen ?: return@LaunchedEffect
                    if (!loggedIn) return@LaunchedEffect
                    val target = i.getStringExtra(Notifier.EXTRA_SCREEN)
                    val visitor = i.getLongExtra(Notifier.EXTRA_VISITOR, 0L)
                    val editorBusy = postsVm.editor.value?.let { it.changed || it.importing > 0 || it.saving } == true
                    if (target != null && screen == "editor" && editorBusy) {
                        pendingNotifScreen = target
                        pendingNotifVisitor = visitor
                    } else {
                        applyNotificationTarget(target, visitor)
                    }
                    opened.value = null
                }

                // Conversation ou commentaires ouverts (connecté) : leur notification n'a plus lieu d'être.
                LaunchedEffect(loggedIn, screen, visitorId) {
                    if (!loggedIn) return@LaunchedEffect
                    when (screen) {
                        "thread" -> Notifier.cancelThread(this@MainActivity, visitorId)
                        "comments" -> Notifier.cancelComments(this@MainActivity)
                    }
                }

                // Si le service détecte que la localisation système vient de basculer, rafraîchit la carte.
                val serviceLocationEnabled by LocationService.locationEnabled.collectAsStateWithLifecycle()
                LaunchedEffect(serviceLocationEnabled) { vm.refreshPermissions() }

                // Les autorisations ont pu changer dans les réglages, ou le système a pu tuer le service.
                LifecycleResumeEffect(Unit) {
                    vm.refreshPermissions()
                    vm.ensureTrackingRunning()
                    onPauseOrDispose { }
                }

                Scaffold(Modifier.fillMaxSize()) { padding ->
                    Box(Modifier.padding(padding)) {
                        val s = settings ?: return@Box
                        val serverUrl = s.serverUrl.trimEnd('/')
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
                            screen == "contacts" -> {
                                val contacts by socialVm.contacts.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                ContactsScreen(
                                    state = contacts,
                                    actions = ContactsActions(
                                        onLoad = socialVm::loadContacts,
                                        onCreate = { data ->
                                            socialVm.createContact(data) { createdId ->
                                                contactId = createdId
                                                screen = "contact"
                                            }
                                        },
                                        onOpen = { id ->
                                            contactId = id
                                            socialVm.openContact(id)
                                            screen = "contact"
                                        },
                                        onDismissError = socialVm::dismissContactError,
                                        onBack = { screen = "home" },
                                    ),
                                )
                            }
                            screen == "contact" -> {
                                val contact by socialVm.contact.collectAsStateWithLifecycle()
                                BackHandler { screen = "contacts" }
                                LaunchedEffect(contactId) {
                                    if (socialVm.contact.value?.contactId != contactId) {
                                        socialVm.openContact(contactId)
                                    }
                                }
                                LaunchedEffect(contact?.deleted) {
                                    if (contact?.deleted == true) screen = "contacts"
                                }
                                contact?.let { detail ->
                                    ContactDetailScreen(
                                        state = detail,
                                        myName = s.displayName ?: s.username,
                                        actions = ContactDetailActions(
                                            onLoad = { socialVm.openContact(contactId) },
                                            onUpdate = { data, onSaved ->
                                                socialVm.updateContact(contactId, data, onSaved)
                                            },
                                            onDelete = { socialVm.deleteContact(contactId) },
                                            onSetShared = { shared -> socialVm.setContactShared(contactId, shared) },
                                            onRegenerateLink = { socialVm.regenerateContactInvitation(contactId) },
                                            onPickPhoto = {
                                                pendingPhotoContactId = contactId
                                                pickContactPhoto.launch(
                                                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                                                )
                                            },
                                            onDeletePhoto = { socialVm.deleteContactPhoto(contactId) },
                                            onOpenThread = { vid ->
                                                visitorId = vid
                                                threadReturnScreen = "contact"
                                                socialVm.openThread(vid)
                                                screen = "thread"
                                            },
                                            onOpenPost = { postId -> openUrl("$serverUrl/fr/p/$postId") },
                                            onReplyComment = { postId, body ->
                                                socialVm.replyToContactComment(contactId, postId, body)
                                            },
                                            onDeleteComment = { cid ->
                                                socialVm.deleteContactComment(contactId, cid)
                                            },
                                            onCall = { phone -> openUrl("tel:${phone.trim()}") },
                                            onEmail = { email -> openUrl("mailto:${email.trim()}") },
                                            onDismissError = socialVm::dismissContactError,
                                            onBack = { screen = "contacts" },
                                        ),
                                    )
                                }
                            }
                            screen == "threads" -> {
                                val threads by socialVm.threads.collectAsStateWithLifecycle()
                                BackHandler { screen = "home" }
                                ThreadsScreen(
                                    state = threads,
                                    onLoad = socialVm::loadThreads,
                                    onOpen = {
                                        visitorId = it
                                        threadReturnScreen = "threads"
                                        socialVm.openThread(it)
                                        screen = "thread"
                                    },
                                    onBack = { screen = "home" },
                                )
                            }
                            screen == "thread" -> {
                                val thread by socialVm.thread.collectAsStateWithLifecycle()
                                BackHandler { screen = threadReturnScreen }
                                // Après une mort du processus, la conversation est rechargée.
                                LaunchedEffect(visitorId) {
                                    if (socialVm.thread.value?.visitorId != visitorId) socialVm.openThread(visitorId)
                                }
                                thread?.let {
                                    ThreadScreen(
                                        state = it,
                                        onRetry = { socialVm.openThread(visitorId) },
                                        onReply = socialVm::reply,
                                        onBack = { screen = threadReturnScreen },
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
                                        onLoad = { socialVm.loadComments() },
                                        onReply = socialVm::replyToComment,
                                        onDelete = socialVm::deleteComment,
                                        onOpenOnSite = { openUrl("$serverUrl/fr/p/$it") },
                                        onDismissError = socialVm::dismissCommentError,
                                        onBack = { screen = "home" },
                                    ),
                                )
                            }
                            screen == "editor" -> {
                                val editor by postsVm.editor.collectAsStateWithLifecycle()
                                val editorMissing by postsVm.editorMissing.collectAsStateWithLifecycle()
                                val publication by vm.publication.collectAsStateWithLifecycle()
                                BackHandler(enabled = editor == null) { screen = "posts" }
                                LaunchedEffect(editorMissing) {
                                    if (editorMissing) {
                                        postsVm.consumeEditorMissing()
                                        screen = "posts"
                                    }
                                }
                                // Après une mort du processus, l'éditeur est rouvert (avec le brouillon sauvegardé).
                                LaunchedEffect(Unit) { if (postsVm.editor.value == null) postsVm.open(editing) }
                                editor?.let { state ->
                                    PostEditorScreen(
                                        state = state,
                                        serverUrl = serverUrl,
                                        delayHours = publication.hours,
                                        actions = EditorActions(
                                            onTitle = postsVm::setTitle,
                                            onBody = postsVm::setBody,
                                            onPublishNow = postsVm::setPublishNow,
                                            onDate = postsVm::setHappenedAt,
                                            onPlace = postsVm::setPlace,
                                            onPickPhotos = {
                                                pickPhotos.launch(
                                                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo),
                                                )
                                            },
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
                                        onOpenDepartements = { openUrl("$serverUrl/fr/#departements") },
                                        onOpenLocationSettings = ::openLocationSettings,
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
                                        onOpenContacts = { screen = "contacts" },
                                        onOpenGuests = { screen = "guests" },
                                        onNewPost = { openEditor(null) },
                                        onOpenSite = { openUrl(s.serverUrl) },
                                        onLogout = vm::logout,
                                    ),
                                )
                            }
                        }

                        pendingNotifScreen?.let { notifScreen ->
                            AlertDialog(
                                onDismissRequest = { pendingNotifScreen = null },
                                title = { Text("Quitter l'éditeur ?") },
                                text = { Text("Votre brouillon en cours reste conservé, vous le retrouverez en revenant.") },
                                confirmButton = {
                                    TextButton(onClick = {
                                        val visitor = pendingNotifVisitor
                                        pendingNotifScreen = null
                                        applyNotificationTarget(notifScreen, visitor)
                                    }) { Text("Ouvrir") }
                                },
                                dismissButton = {
                                    TextButton(onClick = { pendingNotifScreen = null }) { Text("Rester ici") }
                                },
                            )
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

    private fun openLocationSettings() {
        try {
            startActivity(Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS))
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

    companion object {
        private const val KEY_PHOTO_CONTACT_ID = "photo_contact_id"
    }
}
