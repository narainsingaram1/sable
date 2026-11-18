// Container Apps: Proving Grounds (public), sable-server (internal only,
// autoscaled on concurrent requests) and a manually triggered benchmark job.
param name string
param location string
param tags object
param logAnalyticsCustomerId string
param logAnalyticsWorkspaceId string
param appInsightsConnectionString string
param identityId string
param registryServer string
param imageTag string
param storageAccountName string
param resultsShareName string
param openRouterSecretUri string
param anthropicSecretUri string

resource sa 'Microsoft.Storage/storageAccounts@2023-05-01' existing = {
  name: storageAccountName
}

resource env 'Microsoft.App/managedEnvironments@2024-03-01' = {
  name: '${name}-env'
  location: location
  tags: tags
  properties: {
    appLogsConfiguration: {
      destination: 'log-analytics'
      logAnalyticsConfiguration: {
        customerId: logAnalyticsCustomerId
        sharedKey: listKeys(logAnalyticsWorkspaceId, '2022-10-01').primarySharedKey
      }
    }
    workloadProfiles: [{ name: 'Consumption', workloadProfileType: 'Consumption' }]
  }
}

resource resultsMount 'Microsoft.App/managedEnvironments/storages@2024-03-01' = {
  parent: env
  name: 'results'
  properties: {
    azureFile: {
      accountName: sa.name
      accountKey: sa.listKeys().keys[0].value
      shareName: resultsShareName
      accessMode: 'ReadWrite'
    }
  }
}

var registries = [{ server: registryServer, identity: identityId }]
var userIdentity = { type: 'UserAssigned', userAssignedIdentities: { '${identityId}': {} } }

resource pg 'Microsoft.App/containerApps@2024-03-01' = {
  name: '${name}-pg'
  location: location
  tags: tags
  identity: userIdentity
  properties: {
    environmentId: env.id
    workloadProfileName: 'Consumption'
    configuration: {
      registries: registries
      ingress: { external: true, targetPort: 3100, transport: 'auto' }
    }
    template: {
      containers: [
        {
          name: 'proving-grounds'
          image: '${registryServer}/proving-grounds:${imageTag}'
          resources: { cpu: json('0.5'), memory: '1Gi' }
        }
      ]
      // Run state lives in memory per replica: keep exactly one.
      scale: { minReplicas: 1, maxReplicas: 1 }
    }
  }
}

resource sable 'Microsoft.App/containerApps@2024-03-01' = {
  name: '${name}-sable'
  location: location
  tags: tags
  identity: userIdentity
  properties: {
    environmentId: env.id
    workloadProfileName: 'Consumption'
    configuration: {
      registries: registries
      // Not reachable from the internet: the browser API is for the
      // harness / agents inside the environment only.
      ingress: { external: false, targetPort: 7400, transport: 'http', stickySessions: { affinity: 'sticky' } }
    }
    template: {
      containers: [
        {
          name: 'sable-server'
          image: '${registryServer}/sable-server:${imageTag}'
          resources: { cpu: json('2.0'), memory: '4Gi' }
          env: [{ name: 'APPLICATIONINSIGHTS_CONNECTION_STRING', value: appInsightsConnectionString }]
          probes: [{ type: 'Readiness', httpGet: { path: '/healthz', port: 7400 }, periodSeconds: 10 }]
        }
      ]
      scale: {
        minReplicas: 0
        maxReplicas: 5
        rules: [{ name: 'http', http: { metadata: { concurrentRequests: '8' } } }]
      }
    }
  }
}

resource bench 'Microsoft.App/jobs@2024-03-01' = {
  name: '${name}-bench'
  location: location
  tags: tags
  identity: userIdentity
  properties: {
    environmentId: env.id
    workloadProfileName: 'Consumption'
    configuration: {
      triggerType: 'Manual'
      replicaTimeout: 7200
      replicaRetryLimit: 0
      manualTriggerConfig: { parallelism: 1, replicaCompletionCount: 1 }
      registries: registries
      secrets: [
        { name: 'openrouter-api-key', keyVaultUrl: openRouterSecretUri, identity: identityId }
        { name: 'anthropic-api-key', keyVaultUrl: anthropicSecretUri, identity: identityId }
      ]
    }
    template: {
      containers: [
        {
          name: 'bench'
          image: '${registryServer}/sable-agent:${imageTag}'
          // Override per run: az containerapp job start ... --args "run --provider openrouter --model <id>:free"
          args: ['run', '--tasks', 'all', '--budget', '5']
          resources: { cpu: json('0.5'), memory: '1Gi' }
          env: [
            { name: 'PG_URL', value: 'https://${pg.properties.configuration.ingress.fqdn}' }
            { name: 'SABLE_URL', value: 'https://${sable.properties.configuration.ingress.fqdn}' }
            { name: 'BENCH_OUT', value: '/results/run.jsonl' }
            { name: 'OPENROUTER_API_KEY', secretRef: 'openrouter-api-key' }
            { name: 'ANTHROPIC_API_KEY', secretRef: 'anthropic-api-key' }
          ]
          volumeMounts: [{ volumeName: 'results', mountPath: '/results' }]
        }
      ]
      volumes: [{ name: 'results', storageType: 'AzureFile', storageName: resultsMount.name }]
    }
  }
}

output provingGroundsUrl string = 'https://${pg.properties.configuration.ingress.fqdn}'
output sableInternalUrl string = 'https://${sable.properties.configuration.ingress.fqdn}'
output benchJobName string = bench.name
