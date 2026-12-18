<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { getVersion } from '@tauri-apps/api/app'

import { storeToRefs } from 'pinia'
import { useMainStore } from '../stores/main'
import { getEmploymentStatistics, getHistoricalSeconds, getWorkSchedule, holidayRegions, scheduleDays } from '../services/timesheets'
import { useBookingSelection } from '../composables/useBookingSelection'

const { authHeader, currentPage, page, user } = storeToRefs(useMainStore())
const mainStore = useMainStore()

const {
    selectedProjectId, selectedActivityId, projects, selectedProject, availableActivities,
    validSelection, loadingOptions, optionsError, changeProject, loadOptions,
} = useBookingSelection(() => user.value, user.value.project_id, user.value.activity_id)

const appVersion = ref()
const saveMsg = ref('')
const rebuildingCache = ref(false)
const cacheMessage = ref('')

const schedule = ref<Awaited<ReturnType<typeof getWorkSchedule>> | null>(null)
const scheduleError = ref('')
let scheduleRequest = 0

async function loadWorkSchedule() {
    const request = ++scheduleRequest
    schedule.value = null
    scheduleError.value = ''
    if (!user.value.api_url || !user.value.api_token) return
    try {
        const profile = await getWorkSchedule({ ...user.value })
        if (request === scheduleRequest) schedule.value = profile
    } catch (error) {
        if (request === scheduleRequest) scheduleError.value = String(error)
    }
}

async function rebuildHistory() {
    rebuildingCache.value = true
    cacheMessage.value = ''
    try {
        const connection = { ...user.value }
        const contract = await getEmploymentStatistics(connection)
        if (!contract) throw new Error('Complete the missing work schedule in Settings.')
        await getHistoricalSeconds(connection, undefined, true, contract)
        cacheMessage.value = 'History updated successfully.'
    } catch (error) {
        cacheMessage.value = error instanceof Error ? error.message : String(error)
    } finally {
        rebuildingCache.value = false
    }
}

async function saveSettings() {
    user.value.api_url = user.value.api_url.replace(/\/+$/, '')
    authHeader.value = {
        Authorization: `Bearer ${user.value.api_token}`,
    }

    if (!validSelection.value) {
        saveMsg.value = 'Please load choices and select a default project and activity.'
        return
    }
    user.value.project_id = selectedProjectId.value
    user.value.activity_id = selectedActivityId.value
    user.value.project = selectedProject.value!.name
    user.value.activity = availableActivities.value.find((activity) => activity.id === selectedActivityId.value)!.name

    await mainStore.setStore()

    setTimeout(() => {
        saveMsg.value = ''
        if (user.value.activity !== '' && user.value.project !== '') {
            currentPage.value = page.value.Control
        }
    }, 1000)
}

onMounted(async () => {
    if (user.value.api_url && user.value.api_token) loadOptions()
    void loadWorkSchedule()
    appVersion.value = await getVersion()

})
</script>
<template>
    <div class="container">
        <div class="card">
            <form @submit.prevent="saveSettings()" @reset="currentPage = page.Control">
                <input v-model="user.api_token" type="password" placeholder="API Token" required @change="loadWorkSchedule" />
                <input v-model="user.api_url" placeholder="API URL" required @change="loadWorkSchedule" />
                <label for="default-project">Default project</label>
                <select id="default-project" v-model="selectedProjectId" :disabled="loadingOptions || rebuildingCache" required @change="changeProject">
                    <option :value="0" disabled>Select project</option>
                    <option v-if="selectedProjectId && !selectedProject" :value="selectedProjectId" disabled>{{ user.project || 'Unavailable project' }}</option>
                    <option v-for="project in projects" :key="project.id" :value="project.id">
                        {{ project.parentTitle ? `${project.parentTitle} / ${project.name}` : project.name }}
                    </option>
                </select>
                <label for="default-activity">Default activity</label>
                <select id="default-activity" v-model="selectedActivityId" :disabled="loadingOptions || rebuildingCache || !selectedProject" required>
                    <option :value="0" disabled>Select activity</option>
                    <option v-if="selectedActivityId && !validSelection" :value="selectedActivityId" disabled>{{ user.activity || 'Unavailable activity' }}</option>
                    <option v-for="activity in availableActivities" :key="activity.id" :value="activity.id">{{ activity.name }}</option>
                </select>
                <button class="reload-choices" type="button" :disabled="loadingOptions || rebuildingCache || !user.api_url || !user.api_token" @click="loadOptions">
                    {{ loadingOptions ? 'Loading…' : 'Load choices' }}
                </button>
                <p v-if="optionsError" role="alert">{{ optionsError }}</p>

                <label for="holiday-region">Public holidays</label>
                <select id="holiday-region" v-model="user.state">
                    <option value="" hidden>Germany (nationwide)</option>
                    <option v-for="(label, code) in holidayRegions" :key="code" :value="code">{{ label }}</option>
                    <option value="NONE">Do not deduct holidays</option>
                </select>

                <p v-if="scheduleError" role="alert">{{ scheduleError }}</p>
                <template v-if="schedule?.needsStart">
                    <label for="work-start">Work start</label>
                    <input id="work-start" v-model="user.work_start" type="date" />
                </template>
                <template v-if="schedule?.needsHours">
                    <label for="week-hours">Hours per week</label>
                    <input id="week-hours" v-model.number="user.week_hours" type="number" min="0" max="168" step="any" />
                </template>
                <fieldset v-if="schedule?.needsDays" class="workdays">
                    <legend>Workdays</legend>
                    <label v-for="day in [...scheduleDays.slice(1), scheduleDays[0]]" :key="day">
                        <input v-model="user.work_days" type="checkbox" :value="day" />
                        {{ day }}
                    </label>
                </fieldset>

                <div class="btn-group">
                    <button type="reset" :disabled="rebuildingCache">Cancel</button>
                    <button type="submit" :disabled="rebuildingCache || loadingOptions || !validSelection">Save</button>
                </div>
            </form>

            <button
                class="rebuild-cache"
                :disabled="rebuildingCache || !user.api_url || !user.api_token"
                @click="rebuildHistory"
            >{{ rebuildingCache ? 'Updating history…' : 'Reload history' }}</button>
            <p>Reload past months after editing or deleting older timesheets in Kimai.</p>
            <p v-if="cacheMessage" role="status">{{ cacheMessage }}</p>

            <p>Kimaier v{{ appVersion }}</p>
        </div>

        <p>{{ saveMsg }}</p>
    </div>
</template>
<style scoped>
label {
    display: block;
    margin-top: 0.5em;
    font-size: 12px;
}

.card p {
    font-size: 12px;
}

.card {
    display: table;
    flex-wrap: wrap;
    align-content: center;
    margin-top: 10px;
    text-align: center;
}

h5 {
    margin-top: 0;
    margin-bottom: 0.2em;
}

input {
    display: block;
    margin: 0.5em auto 0 auto;
}

input {
    width: 70vw;
    height: 20px;
}

button {
    width: 80px;
    margin: 0.5em 0 0 0;
}

input::-webkit-outer-spin-button,
input::-webkit-inner-spin-button {
    -webkit-appearance: none;
    margin: 0;
}

.workdays {
    margin-top: 0.5em;
    font-size: 12px;
}

.workdays label {
    display: inline-block;
    margin: 0.25em;
}

.workdays input {
    display: inline;
    width: auto;
    height: auto;
    margin: 0;
}

select {
    display: block;
    box-sizing: border-box;
    width: 70vw;
    margin: 0.3em auto 0;
    padding: 3px 6px;
    font-size: 12px;
}

.reload-choices,
.rebuild-cache {
    width: auto;
}

.btn-group {
    display: flex;
    gap: 1em;
    justify-content: center;
}
</style>
