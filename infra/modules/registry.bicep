@minLength(5)
@maxLength(50)
@description('Letters and digits only.')
param name string
param location string
param tags object

resource acr 'Microsoft.ContainerRegistry/registries@2023-07-01' = {
  name: name
  location: location
  tags: tags
  sku: { name: 'Basic' }
  properties: {
    adminUserEnabled: false // pulls use the managed identity
  }
}

output name string = acr.name
output loginServer string = acr.properties.loginServer
