import type { ReactNode } from "react"
import { Folder } from "lucide-react"
import { Avatar, AvatarFallback, AvatarImage } from "@/components/ui/avatar"

export function RepositoryAvatar({ owner, fallback }: { owner: string; fallback?: ReactNode }) {
  // Share the WebView's image cache across repositories and the detail sheet.
  const src = `https://github.com/${encodeURIComponent(owner.toLowerCase())}.png?size=64`
  return <Avatar key={src} className="size-[18px] rounded-[4px] after:rounded-[4px]" aria-hidden="true">
    <AvatarImage src={src} alt="" referrerPolicy="no-referrer" className="rounded-[4px]" />
    <AvatarFallback className="rounded-none bg-transparent">
      {fallback ?? <Folder className="size-full" />}
    </AvatarFallback>
  </Avatar>
}
