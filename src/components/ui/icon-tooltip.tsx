import { Tooltip, TooltipContent, TooltipTrigger } from "./tooltip"
import type { ReactElement } from "react"

export function IconTooltip({
  label,
  side = "top",
  children,
}: {
  label: string
  side?: "top" | "right" | "bottom" | "left"
  children: ReactElement
}) {
  return <Tooltip>
    <TooltipTrigger render={children} />
    <TooltipContent side={side}>{label}</TooltipContent>
  </Tooltip>
}
