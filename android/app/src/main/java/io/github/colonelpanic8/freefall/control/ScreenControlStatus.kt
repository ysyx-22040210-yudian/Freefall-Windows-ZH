package io.github.colonelpanic8.freefall.control

data class ScreenRouteStatus(
    val id: String,
    val label: String,
    val health: Health,
    val detail: String,
) {
    enum class Health {
        READY,
        SETUP_NEEDED,
        ERROR,
    }
}

data class ScreenControlStatus(
    val routes: List<ScreenRouteStatus> = emptyList(),
) {
    val activeRoute: ScreenRouteStatus?
        get() = routes.firstOrNull { it.health == ScreenRouteStatus.Health.READY }

    val ready: Boolean
        get() = activeRoute != null
}
