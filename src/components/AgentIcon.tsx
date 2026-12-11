import { Folder, Globe } from "lucide-react"
import { agentSource } from "@/lib/agentSources"
import { cn } from "@/lib/utils"
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar"

export function AgentIcon({ label, className }: { label: string; className?: string }) {
  const { logo, name } = agentSource(label)
  return <Avatar className={cn("agent-logo rounded-none after:hidden", className)} aria-hidden="true">
    {logo && <AvatarImage src={logo} alt="" className="rounded-none object-contain" />}
    <AvatarFallback className="rounded-none bg-transparent text-inherit">
      {name === "Agents" ? <Globe className="size-full" /> : <Folder className="size-full" />}
    </AvatarFallback>
  </Avatar>
}
