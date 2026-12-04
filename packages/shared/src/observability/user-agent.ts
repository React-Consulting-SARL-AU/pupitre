export interface TCoarseVersioned {
  name: string
  version?: string
}

export interface TCoarseUserAgent {
  browser?: TCoarseVersioned
  os?: TCoarseVersioned
}

const BROWSER_PATTERNS: [string, RegExp][] = [
  ["Edge", /\bEdg(?:e|A|iOS)?\/(\d+)/],
  ["Opera", /\bOPR\/(\d+)/],
  ["Samsung Internet", /\bSamsungBrowser\/(\d+)/],
  ["Firefox", /\b(?:Firefox|FxiOS)\/(\d+)/],
  ["Chrome", /\b(?:Chrome|CriOS)\/(\d+)/],
  ["Safari", /\bVersion\/(\d+)[^ ]* (?:Mobile\/\S+ )?Safari\//],
]

const OS_PATTERNS: [string, RegExp][] = [
  ["Windows", /\bWindows NT (\d+)/],
  ["iOS", /\b(?:iPhone|iPad|iPod).*? OS (\d+)/],
  ["Android", /\bAndroid (\d+)/],
  ["macOS", /\bMac OS X (\d+)/],
  ["Chrome OS", /\bCrOS\b()/],
  ["Linux", /\bLinux\b()/],
]

function firstMatch(
  userAgent: string,
  patterns: [string, RegExp][]
): TCoarseVersioned | undefined {
  for (const [name, pattern] of patterns) {
    const match = pattern.exec(userAgent)

    if (match) {
      return match[1] ? { name, version: match[1] } : { name }
    }
  }
}

export function coarseUserAgent(userAgent: string | null): TCoarseUserAgent {
  if (!userAgent) {
    return {}
  }

  return {
    browser: firstMatch(userAgent, BROWSER_PATTERNS),
    os: firstMatch(userAgent, OS_PATTERNS),
  }
}
