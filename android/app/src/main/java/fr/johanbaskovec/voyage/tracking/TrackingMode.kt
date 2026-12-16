package fr.johanbaskovec.voyage.tracking

/**
 * Réglages d'enregistrement. Le GPS est interrogé toutes les [intervalMs],
 * mais un point n'est gardé que si l'on a bougé d'au moins [minDistanceM],
 * ou si [heartbeatMs] s'est écoulé depuis le dernier point gardé.
 */
enum class TrackingMode(
    val intervalMs: Long,
    val minDistanceM: Float,
    val heartbeatMs: Long,
    /** Le système peut regrouper les mesures pour économiser la batterie. */
    val maxUpdateDelayMs: Long,
) {
    /** Pour les longues journées : la batterie d'abord. */
    ECO(intervalMs = 120_000, minDistanceM = 250f, heartbeatMs = 30 * 60_000, maxUpdateDelayMs = 10 * 60_000),

    /** Le bon compromis pour la plupart des journées. */
    NORMAL(intervalMs = 30_000, minDistanceM = 100f, heartbeatMs = 15 * 60_000, maxUpdateDelayMs = 2 * 60_000),

    /** Randonnée, vélo : un tracé fidèle, au prix de la batterie. */
    PRECISE(intervalMs = 5_000, minDistanceM = 25f, heartbeatMs = 5 * 60_000, maxUpdateDelayMs = 0),
}

/** Précision au-delà de laquelle une mesure est ignorée (le serveur fait de même). */
const val MAX_ACCURACY_M = 100f
