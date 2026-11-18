param name string
param location string
param tags object
param principalId string
@secure()
param openRouterApiKey string
@secure()
param anthropicApiKey string

var secretsUser = subscriptionResourceId('Microsoft.Authorization/roleDefinitions', '4633458b-17de-408a-b874-0445c86b69e6')

resource kv 'Microsoft.KeyVault/vaults@2023-07-01' = {
  name: take(name, 24)
  location: location
  tags: tags
  properties: {
    tenantId: subscription().tenantId
    sku: { family: 'A', name: 'standard' }
    enableRbacAuthorization: true
    enableSoftDelete: true
    softDeleteRetentionInDays: 7
  }
}

// Placeholders keep the secret URIs valid even when no key is supplied; the
// benchmark job fails fast with a clear error until a real key is set.
resource openrouter 'Microsoft.KeyVault/vaults/secrets@2023-07-01' = {
  parent: kv
  name: 'openrouter-api-key'
  properties: { value: empty(openRouterApiKey) ? 'unset' : openRouterApiKey }
}

resource anthropic 'Microsoft.KeyVault/vaults/secrets@2023-07-01' = {
  parent: kv
  name: 'anthropic-api-key'
  properties: { value: empty(anthropicApiKey) ? 'unset' : anthropicApiKey }
}

resource read 'Microsoft.Authorization/roleAssignments@2022-04-01' = {
  name: guid(kv.id, principalId, secretsUser)
  scope: kv
  properties: {
    roleDefinitionId: secretsUser
    principalId: principalId
    principalType: 'ServicePrincipal'
  }
}

output name string = kv.name
output openRouterSecretUri string = openrouter.properties.secretUri
output anthropicSecretUri string = anthropic.properties.secretUri
