// Sable on Azure.
//
//   az group create -n sable-rg -l eastus2
//   az deployment group create -g sable-rg -f infra/main.bicep -p infra/main.bicepparam
//
// Always: monitoring, registry, identity, Key Vault, storage, Container Apps
// (Proving Grounds + sable-server + an on-demand benchmark job).
// Optional (deployAks=true): an AKS cluster with KEDA and an autoscaled
// browser node pool for running many sessions in parallel.

targetScope = 'resourceGroup'

@description('Short lowercase prefix for resource names.')
@minLength(3)
@maxLength(10)
param prefix string = 'sable'

param location string = resourceGroup().location

@description('Image tag pushed by CI (e.g. the git SHA).')
param imageTag string = 'latest'

@description('Pull images from this registry instead of creating one (leave empty to create).')
param existingRegistryServer string = ''

@secure()
@description('OpenRouter API key (optional; stored in Key Vault).')
param openRouterApiKey string = ''

@secure()
@description('Anthropic API key (optional; stored in Key Vault).')
param anthropicApiKey string = ''

@description('Also create an AKS cluster with KEDA for the browser fleet.')
param deployAks bool = false

@description('Deploy the container apps. First deployment: false, so the registry exists before CI pushes images.')
param deployApps bool = true

param tags object = {
  project: 'sable'
}

var suffix = uniqueString(resourceGroup().id)

module monitoring 'modules/monitoring.bicep' = {
  name: 'monitoring'
  params: { name: '${prefix}-${suffix}', location: location, tags: tags }
}

module registry 'modules/registry.bicep' = if (empty(existingRegistryServer)) {
  name: 'registry'
  params: { name: '${prefix}${suffix}', location: location, tags: tags }
}

var registryServer = empty(existingRegistryServer) ? registry.outputs.loginServer : existingRegistryServer

module identity 'modules/identity.bicep' = {
  name: 'identity'
  params: { name: '${prefix}-id-${suffix}', location: location, tags: tags }
}

module storage 'modules/storage.bicep' = {
  name: 'storage'
  params: { name: '${prefix}st${suffix}', location: location, tags: tags, principalId: identity.outputs.principalId }
}

module vault 'modules/keyvault.bicep' = {
  name: 'keyvault'
  params: {
    name: '${prefix}-kv-${suffix}'
    location: location
    tags: tags
    principalId: identity.outputs.principalId
    openRouterApiKey: openRouterApiKey
    anthropicApiKey: anthropicApiKey
  }
}

module acrPull 'modules/acr-pull.bicep' = if (empty(existingRegistryServer)) {
  name: 'acr-pull'
  params: { registryName: registry.outputs.name, principalId: identity.outputs.principalId }
}

module apps 'modules/containerapps.bicep' = if (deployApps) {
  name: 'containerapps'
  dependsOn: [acrPull]
  params: {
    name: '${prefix}-${suffix}'
    location: location
    tags: tags
    logAnalyticsCustomerId: monitoring.outputs.customerId
    logAnalyticsWorkspaceId: monitoring.outputs.workspaceId
    appInsightsConnectionString: monitoring.outputs.appInsightsConnectionString
    identityId: identity.outputs.id
    registryServer: registryServer
    imageTag: imageTag
    storageAccountName: storage.outputs.name
    resultsShareName: storage.outputs.resultsShare
    openRouterSecretUri: vault.outputs.openRouterSecretUri
    anthropicSecretUri: vault.outputs.anthropicSecretUri
  }
}

module aks 'modules/aks.bicep' = if (deployAks) {
  name: 'aks'
  params: {
    name: '${prefix}-aks-${suffix}'
    location: location
    tags: tags
    logAnalyticsWorkspaceId: monitoring.outputs.workspaceId
  }
}

output provingGroundsUrl string = deployApps ? apps.outputs.provingGroundsUrl : ''
output sableInternalUrl string = deployApps ? apps.outputs.sableInternalUrl : ''
output benchJobName string = deployApps ? apps.outputs.benchJobName : ''
output registryServer string = registryServer
output keyVaultName string = vault.outputs.name
output aksName string = deployAks ? aks.outputs.name : ''
