package dev.nimbus.media.tv.player

/**
 * Whether the app's screen is showing (picture-in-picture counts). The activity keeps it; the players read it, so that a
 * video that finishes loading after the user has left starts paused instead of playing unseen.
 */
object AppVisibility {
    @Volatile var visible = true

    /** The "Background audio" setting. */
    @Volatile var backgroundAudio = false

    /** The user left while a video was open and wants its sound to go on. */
    @Volatile var listening = false

    val mayPlay: Boolean get() = visible || listening
}
