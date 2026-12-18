<script setup lang="ts">
import dayjs from 'dayjs'
import timezone from 'dayjs/plugin/timezone.js'
import { onMounted, onBeforeUnmount, ref } from 'vue'
import { storeToRefs } from 'pinia'
import { useMainStore } from '../stores/main'
import Footer from './Footer.vue'
import helper from '../helpers/helper'
import { getActivities, getEmploymentStatistics, getHistoricalSeconds, type EmploymentStatistics } from '../services/timesheets'

dayjs.Ls.en.weekStart = 1
dayjs.extend(timezone)

const {
    user,
    timeToday,
    timeMonth,
    timeWeek,
    timeLeft,
    totalOvertime,
    targetHours,
    todaysActivities,
    monthActivities,
    weekActivities,
} = storeToRefs(useMainStore())
const statisticsTimeout = ref()
const employment = ref<EmploymentStatistics | null>(null)
const totalWorkSeconds = ref(0)

const statisticsError = ref('')
const statisticsReady = ref(false)
let disposed = false

function getWeekActivities(activities: any[]) {
    let activitiesList = []

    for (const act of activities) {
        const begin = dayjs(act.begin)

        if (dayjs().isSame(begin, 'week')) {
            activitiesList.push(act)
        }
    }

    return activitiesList
}

function setTimer(time: any, activities: any[]): number {
    if (activities.length === 0) {
        return 0
    }

    let timeDiff = 0

    for (const act of activities) {
        const begin = dayjs(act.begin)

        if (act.end) {
            timeDiff += act.duration
        } else {
            timeDiff += Math.max(0, time.diff(begin, 'second'))
        }
    }

    return timeDiff
}

let currentDate = ''
let lastFetch = 0

async function status() {
    try {
        const time = dayjs()
        const date = time.format('YYYY-MM-DD')
        if (date !== currentDate || Date.now() - lastFetch >= 60_000) {
            const connection = { ...user.value }
            const contract = await getEmploymentStatistics(connection)
            const day = contract?.today ?? date
            const end = `${day}T23:59:59`
            const [today, month, history] = await Promise.all([
                getActivities(connection, `${day}T00:00:00`, end),
                getActivities(connection, `${day.slice(0, 7)}-01T00:00:00`, end),
                contract ? getHistoricalSeconds(connection, time, false, contract) : 0,
            ])
            if (disposed) return
            employment.value = contract
            totalWorkSeconds.value = history
            targetHours.value = (contract?.monthTargetSeconds ?? 0) / 3600
            todaysActivities.value = today
            monthActivities.value = month
            weekActivities.value = getWeekActivities([...month])
            currentDate = date
            lastFetch = Date.now()
        }
        timeToday.value = setTimer(time, todaysActivities.value)
        timeMonth.value = setTimer(time, monthActivities.value)
        timeWeek.value = setTimer(time, weekActivities.value)
        const contract = employment.value
        if (contract) {
            const eligibleActivities = monthActivities.value.filter((activity) => {
                const day = activity.begin.slice(0, 10)
                return day >= contract.start && (!contract.end || day <= contract.end)
            })
            const worked = setTimer(time, eligibleActivities)
            timeLeft.value = contract.monthTargetSeconds - worked
            totalOvertime.value = contract.targetThroughTodaySeconds - (totalWorkSeconds.value + worked)
        }
        statisticsError.value = ''
        statisticsReady.value = true
    } catch (error) {
        statisticsError.value = error instanceof Error ? error.message : String(error)
    } finally {
        if (!disposed) statisticsTimeout.value = setTimeout(status, statisticsError.value ? 60_000 : 1000)
    }
}

onMounted(() => {
    status()
})

onBeforeUnmount(() => {
    disposed = true
    clearTimeout(statisticsTimeout.value)
})
</script>
<template>
    <div class="container">
        <div class="card">
            <p v-if="statisticsError" role="alert">{{ statisticsError }}</p>
            <p v-else-if="!statisticsReady">Loading statistics…</p>
            <div v-else class="table">
                <div class="cell name-col"><strong>Today:</strong></div>
                <div class="cell">{{ helper.secToHMS(timeToday) }}</div>
                <div class="cell name-col"><strong>Week:</strong></div>
                <div class="cell">{{ helper.secToHM(timeWeek) }}</div>
                <div class="cell name-col"><strong>Month:</strong></div>
                <div class="cell">{{ helper.secToHM(timeMonth) }}</div>
                <template v-if="employment">
                    <div class="cell name-col"><strong>Target:</strong></div>
                    <div class="cell">{{ helper.secToHM(targetHours * 3600) }}</div>
                    <div class="cell name-col"><strong>Left:</strong></div>
                    <div class="cell">{{ helper.secToHM(timeLeft) }}</div>
                    <div class="cell name-col"><strong>Overtime:</strong></div>
                    <div class="cell">
                        {{
                            totalOvertime <= 0
                                ? helper.secToHM(Math.abs(totalOvertime))
                                : `-${helper.secToHM(totalOvertime)}`
                        }}
                    </div>
                </template>
                <div v-else class="cell no-schedule">Complete the missing work schedule in Settings.</div>
            </div>
        </div>

        <Footer />
    </div>
</template>
<style scoped>
* {
    box-sizing: border-box;
}

.table {
    max-width: 165px;
    margin: 0 auto 20px auto;
}
.table:after {
    content: '';
    display: table;
    clear: both;
}
.cell {
    float: left;
    text-align: left;
    padding: 0px 2px 0px 2px;
}

.no-schedule {
    width: 100%;
    margin-top: 6px;
}

.name-col {
    width: 52%;
    min-width: 80px;
}

@media screen and (max-width: 200px) {
    .container {
        padding-top: 1vh;
    }

    .cell {
        width: 100%;
    }

    .no-schedule {
    width: 100%;
    margin-top: 6px;
}

.name-col {
        margin-top: 10px;
    }
}
</style>
