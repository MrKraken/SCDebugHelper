/** Which Star Citizen backend a channel uses: LIVE and HOTFIX run on production, every other channel on PTU. */
export function backendForChannel(channel: string | null | undefined): "LIVE" | "PTU" | null {
    if (!channel) return null;
    const c = channel.trim().toUpperCase();
    return c === "LIVE" || c === "HOTFIX" ? "LIVE" : "PTU";
}

/** `PTU` or `HOTFIX · LIVE backend`, for badges. */
export function channelLabel(channel: string | null | undefined): string {
    const backend = backendForChannel(channel);
    if (!channel || !backend) return "—";
    const name = channel.toUpperCase();
    return name === backend ? name : `${name} · ${backend} backend`;
}
