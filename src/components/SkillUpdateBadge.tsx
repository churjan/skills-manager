import { Badge } from "@/components/ui/badge"
import type { SkillUpdate } from "@/lib/model"

export function SkillUpdateBadge({
  update,
  justUpdated = false,
  updating = false,
}: {
  update?: SkillUpdate
  justUpdated?: boolean
  updating?: boolean
}) {
  if (updating) {
    return <Badge variant="update">更新中…</Badge>
  }
  if (update?.status === "auto") {
    return (
      <Badge variant="update" title="纯文件技能，支持一键更新" aria-label="纯文件技能，支持一键更新">
        可更新
      </Badge>
    )
  }
  if (update?.status === "manual") {
    const detail = update.markers?.length
      ? `检测到环境或依赖特征（${update.markers.join("、")}），建议手动更新`
      : "含环境或依赖，建议手动更新"
    return (
      <Badge variant="updateManual" title={detail} aria-label={detail}>
        需手动更新
      </Badge>
    )
  }
  if (justUpdated) {
    return (
      <Badge variant="secondary" title="已更新至最新版本">
        已最新
      </Badge>
    )
  }
  return null
}
