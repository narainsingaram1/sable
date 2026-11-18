// Optional AKS cluster for a large browser fleet: a small system pool plus a
// "browsers" pool that autoscales from zero, KEDA for event-driven scaling
// of sable-server replicas, workload identity, and Container Insights.
param name string
param location string
param tags object
param logAnalyticsWorkspaceId string
param browserVmSize string = 'Standard_D4s_v5'
param maxBrowserNodes int = 10

resource aks 'Microsoft.ContainerService/managedClusters@2024-05-01' = {
  name: name
  location: location
  tags: tags
  identity: { type: 'SystemAssigned' }
  properties: {
    dnsPrefix: name
    enableRBAC: true
    agentPoolProfiles: [
      {
        name: 'system'
        mode: 'System'
        count: 1
        vmSize: 'Standard_D2s_v5'
        osType: 'Linux'
      }
      {
        name: 'browsers'
        mode: 'User'
        vmSize: browserVmSize
        osType: 'Linux'
        enableAutoScaling: true
        minCount: 0
        maxCount: maxBrowserNodes
        nodeLabels: { workload: 'browsers' }
        nodeTaints: ['workload=browsers:NoSchedule']
      }
    ]
    oidcIssuerProfile: { enabled: true }
    securityProfile: { workloadIdentity: { enabled: true } }
    workloadAutoScalerProfile: { keda: { enabled: true } }
    addonProfiles: {
      omsagent: { enabled: true, config: { logAnalyticsWorkspaceResourceID: logAnalyticsWorkspaceId } }
    }
  }
}

output name string = aks.name
