import { ref } from 'vue'

export const historyOnlyOngoing = ref(false)
/// 日历筛选的日期（YYYY-MM-DD），空表示不筛
export const historySelectedDate = ref<string>()
