param name string
param location string
param tags object

resource acr 'Microsoft.ContainerRegistry/registries@2023-07-01' = {
  name: take(replace(name, '-', ''), 50)
  location: location
  tags: tags
  sku: { name: 'Basic' }
  properties: {
    adminUserEnabled: false // pulls use the managed identity
  }
}

output name string = acr.name
output loginServer string = acr.properties.loginServer
