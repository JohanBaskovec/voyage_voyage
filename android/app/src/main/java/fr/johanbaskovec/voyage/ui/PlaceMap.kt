package fr.johanbaskovec.voyage.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import fr.johanbaskovec.voyage.R
import org.maplibre.android.MapLibre
import org.maplibre.android.camera.CameraPosition
import org.maplibre.android.geometry.LatLng
import org.maplibre.android.maps.MapLibreMapOptions
import org.maplibre.android.maps.MapView

/** Fond de carte OpenFreeMap, plus détaillé que celui du site pour s'y retrouver. */
private const val MAP_STYLE = "https://tiles.openfreemap.org/styles/liberty"

/**
 * Carte centrée sur un lieu, avec une épingle au centre. Si [onMoved] est
 * donné, on déplace la carte sous l'épingle pour choisir le lieu.
 */
@Composable
fun PlaceMap(
    lat: Double,
    lon: Double,
    modifier: Modifier = Modifier,
    zoom: Double = 13.0,
    onMoved: ((Double, Double) -> Unit)? = null,
) {
    val mapView = rememberMapView()
    val currentOnMoved = rememberUpdatedState(onMoved)
    val interactive = onMoved != null

    Box(modifier) {
        AndroidView(factory = { mapView }, modifier = Modifier.fillMaxSize())
        Icon(
            painterResource(R.drawable.ic_pin),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.secondary,
            // La pointe de l'épingle, et non son centre, marque le lieu.
            modifier = Modifier.align(Alignment.Center).size(40.dp).offset(y = (-18).dp),
        )
    }

    LaunchedEffect(mapView) {
        mapView.getMapAsync { map ->
            map.setStyle(MAP_STYLE)
            map.uiSettings.isRotateGesturesEnabled = false
            map.uiSettings.isTiltGesturesEnabled = false
            if (!interactive) map.uiSettings.setAllGesturesEnabled(false)
            map.cameraPosition = CameraPosition.Builder().target(LatLng(lat, lon)).zoom(zoom).build()
            if (interactive) {
                fun report() {
                    map.cameraPosition.target?.let { t -> currentOnMoved.value?.invoke(t.latitude, t.longitude) }
                }
                map.addOnCameraMoveListener { report() }
                map.addOnCameraIdleListener { report() }
            }
        }
    }
    // Aperçu : suit le lieu choisi ailleurs sans relancer un second getMapAsync au premier rendu.
    if (!interactive) {
        val initialized = remember(mapView) { BooleanArray(1) }
        LaunchedEffect(lat, lon) {
            if (!initialized[0]) {
                initialized[0] = true
                return@LaunchedEffect
            }
            mapView.getMapAsync { map ->
                map.cameraPosition = CameraPosition.Builder().target(LatLng(lat, lon)).zoom(zoom).build()
            }
        }
    }
}

/** MapView qui suit le cycle de vie de l'écran (obligatoire avec MapLibre). */
@Composable
private fun rememberMapView(): MapView {
    val context = LocalContext.current
    val mapView = remember {
        MapLibre.getInstance(context.applicationContext)
        // TextureView : la carte respecte les coins arrondis et le défilement de la page.
        val options = MapLibreMapOptions.createFromAttributes(context).textureMode(true)
        MapView(context, options).apply { onCreate(null) }
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle, mapView) {
        var started = false
        var resumed = false
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> { mapView.onStart(); started = true }
                Lifecycle.Event.ON_RESUME -> { mapView.onResume(); resumed = true }
                Lifecycle.Event.ON_PAUSE -> { mapView.onPause(); resumed = false }
                Lifecycle.Event.ON_STOP -> { mapView.onStop(); started = false }
                else -> {}
            }
        }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            if (resumed) mapView.onPause()
            if (started) mapView.onStop()
            mapView.onDestroy()
        }
    }
    return mapView
}
