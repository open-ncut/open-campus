import Svg, {Circle, Path} from 'react-native-svg'

/**
 * X-style "slash ring" translation icon: a ring crossed by a diagonal line
 * that extends slightly past the ring at both ends.
 */
export function TranslationSlashIcon({
  size = 16,
  color,
}: {
  size?: number
  color: string
}) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Circle cx="12" cy="12" r="8" stroke={color} strokeWidth="2.2" />
      <Path
        d="M1.5 22.5 22.5 1.5"
        stroke={color}
        strokeWidth="2.2"
        strokeLinecap="round"
      />
    </Svg>
  )
}

/*
 * Eight rounded teeth with a center hole, matching the compact cog shown next
 * to X's translation links.
 */
const GEAR_PATH =
  'M12 2.6 L12.31 2.61 L12.61 2.62 L12.92 2.65 L13.23 2.68 L13.53 2.73 L13.83 2.78 L14.13 2.85 L14.35 3.22 L14.38 4.17 L14.37 5.03 L14.54 5.26 L14.76 5.35 L14.97 5.44 L15.26 5.4 L15.86 4.78 L16.54 4.13 L16.96 4.02 L17.22 4.18 L17.48 4.36 L17.72 4.54 L17.96 4.73 L18.2 4.93 L18.43 5.14 L18.65 5.35 L18.86 5.57 L19.07 5.8 L19.27 6.04 L19.46 6.28 L19.64 6.52 L19.82 6.78 L19.98 7.04 L19.87 7.46 L19.22 8.14 L18.6 8.74 L18.56 9.03 L18.65 9.24 L18.74 9.46 L18.97 9.63 L19.83 9.62 L20.78 9.65 L21.15 9.87 L21.22 10.17 L21.27 10.47 L21.32 10.77 L21.35 11.08 L21.38 11.39 L21.39 11.69 L21.4 12 L21.39 12.31 L21.38 12.61 L21.35 12.92 L21.32 13.23 L21.27 13.53 L21.22 13.83 L21.15 14.13 L20.78 14.35 L19.83 14.38 L18.97 14.37 L18.74 14.54 L18.65 14.76 L18.56 14.97 L18.6 15.26 L19.22 15.86 L19.87 16.54 L19.98 16.96 L19.82 17.22 L19.64 17.48 L19.46 17.72 L19.27 17.96 L19.07 18.2 L18.86 18.43 L18.65 18.65 L18.43 18.86 L18.2 19.07 L17.96 19.27 L17.72 19.46 L17.48 19.64 L17.22 19.82 L16.96 19.98 L16.54 19.87 L15.86 19.22 L15.26 18.6 L14.97 18.56 L14.76 18.65 L14.54 18.74 L14.37 18.97 L14.38 19.83 L14.35 20.78 L14.13 21.15 L13.83 21.22 L13.53 21.27 L13.23 21.32 L12.92 21.35 L12.61 21.38 L12.31 21.39 L12 21.4 L11.69 21.39 L11.39 21.38 L11.08 21.35 L10.77 21.32 L10.47 21.27 L10.17 21.22 L9.87 21.15 L9.65 20.78 L9.62 19.83 L9.63 18.97 L9.46 18.74 L9.24 18.65 L9.03 18.56 L8.74 18.6 L8.14 19.22 L7.46 19.87 L7.04 19.98 L6.78 19.82 L6.52 19.64 L6.28 19.46 L6.04 19.27 L5.8 19.07 L5.57 18.86 L5.35 18.65 L5.14 18.43 L4.93 18.2 L4.73 17.96 L4.54 17.72 L4.36 17.48 L4.18 17.22 L4.02 16.96 L4.13 16.54 L4.78 15.86 L5.4 15.26 L5.44 14.97 L5.35 14.76 L5.26 14.54 L5.03 14.37 L4.17 14.38 L3.22 14.35 L2.85 14.13 L2.78 13.83 L2.73 13.53 L2.68 13.23 L2.65 12.92 L2.62 12.61 L2.61 12.31 L2.6 12 L2.61 11.69 L2.62 11.39 L2.65 11.08 L2.68 10.77 L2.73 10.47 L2.78 10.17 L2.85 9.87 L3.22 9.65 L4.17 9.62 L5.03 9.63 L5.26 9.46 L5.35 9.24 L5.44 9.03 L5.4 8.74 L4.78 8.14 L4.13 7.46 L4.02 7.04 L4.18 6.78 L4.36 6.52 L4.54 6.28 L4.73 6.04 L4.93 5.8 L5.14 5.57 L5.35 5.35 L5.57 5.14 L5.8 4.93 L6.04 4.73 L6.28 4.54 L6.52 4.36 L6.78 4.18 L7.04 4.02 L7.46 4.13 L8.14 4.78 L8.74 5.4 L9.03 5.44 L9.24 5.35 L9.46 5.26 L9.63 5.03 L9.62 4.17 L9.65 3.22 L9.87 2.85 L10.17 2.78 L10.47 2.73 L10.77 2.68 L11.08 2.65 L11.39 2.62 L11.69 2.61 Z'

export function TranslationGearIcon({
  size = 16,
  color,
}: {
  size?: number
  color: string
}) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d={GEAR_PATH}
        stroke={color}
        strokeWidth="1.9"
        strokeLinejoin="round"
      />
      <Circle cx="12" cy="12" r="3.2" stroke={color} strokeWidth="1.9" />
    </Svg>
  )
}

const THUMB_PATH =
  'M14 9V5a3 3 0 0 0-3-3l-4 9v11h11.28a2 2 0 0 0 2-1.7l1.38-9a2 2 0 0 0-2-2.3zM7 22H4a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2h3'

export function TranslationThumbIcon({
  direction,
  size = 16,
  color,
  filled = false,
}: {
  direction: 'up' | 'down'
  size?: number
  color: string
  filled?: boolean
}) {
  return (
    <Svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden
      style={
        direction === 'down' ? {transform: [{rotate: '180deg'}]} : undefined
      }>
      <Path
        d={THUMB_PATH}
        fill={filled ? color : 'none'}
        stroke={color}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </Svg>
  )
}
