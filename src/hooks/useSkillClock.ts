import { useEffect, useState } from "react"
import type { Skill } from "@/lib/model"
import { NEW_SKILL_DURATION } from "@/lib/newSkills"

// Expire list badges while idle and refresh the clock after resuming the app.
export function useSkillClock(skills: Skill[]) {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    const update = () => setNow(Date.now())
    let next = now + 60_000
    for (const { installedAt } of skills) {
      if (installedAt === null || !Number.isFinite(installedAt) || installedAt <= 0) continue
      for (const boundary of [installedAt, installedAt + NEW_SKILL_DURATION]) {
        if (boundary > now) next = Math.min(next, boundary)
      }
    }
    const timer = window.setTimeout(update, Math.max(0, next - Date.now() + 1))
    window.addEventListener("focus", update)
    document.addEventListener("visibilitychange", update)
    return () => {
      window.clearTimeout(timer)
      window.removeEventListener("focus", update)
      document.removeEventListener("visibilitychange", update)
    }
  }, [skills, now])
  return now
}
