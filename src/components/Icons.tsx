import type { ReactNode } from "react";

function Icon({ children, size = 15 }: { children: ReactNode; size?: number }) {
    return (
        <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            {children}
        </svg>
    );
}

/** Eye with a line through it: streamer mode hides sensitive values. */
export const EyeOffIcon = () => (
    <Icon>
        <path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z" />
        <circle cx="12" cy="12" r="3" />
        <path d="M4 4l16 16" />
    </Icon>
);

/** A small window over a larger one: the micro window. */
export const MicroIcon = () => (
    <Icon>
        <rect x="2.5" y="4.5" width="19" height="15" rx="2" />
        <rect x="11" y="11.5" width="8" height="5" rx="1" fill="currentColor" stroke="none" />
    </Icon>
);

export const PinIcon = () => (
    <Icon>
        <path d="M12 17v5" />
        <path d="M9 3h6l-1 6 3.5 3.5V15h-11v-2.5L10 9 9 3Z" />
    </Icon>
);
